// Webview del PyxPic Code Configurator. Dibuja la vista que manda la extensión (mcc/view.js) y le devuelve cada cambio.
// Distribución de MCC: Resources a la izquierda, Composer al centro, Package View a la derecha, Pin Manager abajo.
(function () {
  "use strict";
  const vscode = acquireVsCodeApi();
  const app = document.getElementById("app");
  const saved = vscode.getState() || {};
  let view;
  let bottomTab = saved.bottomTab || "grid";
  let composerTab = saved.composerTab || "easy";
  let popover;

  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const post = (m) => vscode.postMessage(m);
  const remember = () => vscode.setState({ bottomTab, composerTab });
  const level = (l) => (l === "error" ? "error" : l === "warning" ? "warning" : "info");
  const ICON = { error: "✖", warning: "▲", info: "ℹ" };

  function topbar(v) {
    const errors = v.messages.filter((m) => m.level === "error").length;
    const warnings = v.messages.filter((m) => m.level === "warning").length;
    return `<header class="topbar">
      <div class="brand"><strong>PyxPic Code Configurator</strong><span>${esc(v.folder || "")}</span></div>
      <button class="chip-button" data-action="changeDevice" title="Cambiar de PIC">${esc(v.device.name)}<small>${esc(v.device.arch)} · ${v.device.memory?.program_words || "?"} palabras · ${esc(v.device.pack || "")}</small></button>
      <span class="badge ${v.device.pyxpic ? "ok" : "xc8"}" title="${v.device.pyxpic ? "PyxPic tiene Device Pack de este PIC" : "PyxPic todavía no compila este PIC; el código es para XC8"}">${v.device.pyxpic ? "PyxPic + XC8" : "solo XC8"}</span>
      <label class="lang">Lenguaje <select data-action="language">${[["c", "C (XC8 / MCC)"], ["python", "Python (PyxPic)"], ["basic", "BASIC (PyxPic)"], ["asm", "Ensamblador PIC-AS"]].map(([value, label]) => `<option value="${value}"${v.language === value ? " selected" : ""}>${label}</option>`).join("")}</select></label>
      <span class="status ${errors ? "error" : warnings ? "warning" : "ok"}" role="status">${errors ? `${errors} error(es)` : warnings ? `${warnings} aviso(s)` : "Configuración válida"}</span>
      <button class="primary" data-action="generate" title="Escribir el código en la carpeta del proyecto">Generate</button>
    </header>`;
  }

  function resources(v) {
    const project = v.resources.project;
    const group = (name) => project.filter((r) => r.group === name);
    const item = (r) => `<li class="res${v.selected === r.id ? " active" : ""}"><button class="res-name" data-select="${esc(r.id)}">${esc(r.title)}${r.errors ? `<span class="dot error" title="${r.errors} error(es)"></span>` : ""}${r.count ? `<span class="count">${r.count}</span>` : ""}</button>${r.fixed ? "" : `<button class="icon" data-remove="${esc(r.id)}" title="Quitar ${esc(r.title)}" aria-label="Quitar ${esc(r.title)}">✕</button>`}</li>`;
    return `<aside class="resources">
      <section><h2>Project Resources</h2>
        <h3>System</h3><ul>${group("System").map(item).join("")}</ul>
        <h3>Peripherals</h3><ul>${group("Peripherals").map(item).join("") || '<li class="empty">Agrega periféricos desde Device Resources.</li>'}</ul>
      </section>
      <section><h2>Device Resources</h2>
        ${v.resources.device.map((g) => `<details open><summary>${esc(g.group)}</summary><ul>${g.items.map((i) => `<li class="res${i.added ? " added" : ""}${i.unsupported ? " unsupported" : ""}"><span class="res-name" title="${esc(i.unsupported || "")}">${esc(i.title)}</span>${i.added ? '<span class="tick" title="Agregado">✓</span>' : i.unsupported ? '<span class="tick" title="' + esc(i.unsupported) + '">—</span>' : `<button class="icon add" data-add="${esc(i.id)}" title="Agregar ${esc(i.title)}" aria-label="Agregar ${esc(i.title)}">＋</button>`}</li>`).join("")}</ul></details>`).join("")}
      </section>
    </aside>`;
  }

  function field(f, target) {
    if (f.section) return `<p class="section">${esc(f.section)}</p>`;
    const id = `f-${target}-${f.key}`.replace(/\W/g, "_");
    const data = `data-target="${esc(target)}" data-key="${esc(f.key)}" data-type="${esc(f.type)}"`;
    let control;
    switch (f.type) {
      case "select":
        if (f.editable) {
          control = `<input id="${id}" list="${id}-list" ${data} value="${esc(f.value)}"><datalist id="${id}-list">${f.options.map((o) => `<option value="${esc(o.value)}">${esc(o.label)}</option>`).join("")}</datalist>`;
        } else {
          control = `<select id="${id}" ${data}>${f.options.map((o) => `<option value="${esc(o.value)}"${String(o.value) === String(f.value) ? " selected" : ""}>${esc(o.label)}</option>`).join("")}</select>`;
        }
        break;
      case "bool":
        return `<label class="field check"><input type="checkbox" ${data}${f.value ? " checked" : ""}><span>${esc(f.label)}</span></label>`;
      case "number":
        control = `<input id="${id}" type="number" ${data} value="${esc(f.value)}"${f.min !== undefined ? ` min="${f.min}"` : ""}${f.max !== undefined ? ` max="${f.max}"` : ""} step="any">`;
        break;
      case "time":
        control = `<input id="${id}" ${data} value="${esc(f.value)}" placeholder="1ms, 250us, 2s" spellcheck="false">`;
        break;
      case "hz":
        control = `<input id="${id}" ${data} value="${esc(f.value)}" placeholder="4000000, 20MHz, 32.768kHz" spellcheck="false">`;
        break;
      case "channels":
        control = `<div class="channels">${f.options.map((o) => `<label><input type="checkbox" data-target="${esc(target)}" data-key="${esc(f.key)}" data-type="channel" value="${esc(o.value)}"${(f.value || []).map(String).includes(String(o.value)) ? " checked" : ""}>${esc(o.label)}</label>`).join("")}</div>`;
        break;
      case "readonly":
        control = `<output id="${id}">${esc(f.value)}</output>`;
        break;
      default:
        control = `<input id="${id}" ${data} value="${esc(f.value)}">`;
    }
    return `<div class="field"><label for="${id}">${esc(f.label)}</label>${control}${f.hint ? `<small>${esc(f.hint)}</small>` : ""}</div>`;
  }

  function info(list) {
    if (!list?.length) return "";
    return `<dl class="info">${list.map((i) => `<div class="${i.level ? level(i.level) : ""}"><dt>${esc(i.label)}</dt><dd>${esc(i.value)}</dd></div>`).join("")}</dl>`;
  }

  function messages(list) {
    if (!list?.length) return "";
    return `<ul class="messages">${list.map((m) => `<li class="${level(m.level)}"><span aria-hidden="true">${ICON[level(m.level)]}</span>${esc(m.text)}</li>`).join("")}</ul>`;
  }

  function registerTable(list) {
    if (!list.length) return '<p class="empty">Este módulo no escribe registros.</p>';
    return `<table class="regs"><thead><tr><th>Registro</th><th>Dirección</th><th>Valor</th><th>Binario</th><th>Campos</th><th>Módulos</th></tr></thead><tbody>${list
      .map((r) => `<tr><th scope="row">${esc(r.name)}</th><td><code>${esc(r.address)}</code></td><td><code>${esc(r.hex)}</code></td><td><code>${esc(r.bin)}</code></td><td class="fields">${r.fields.map((f) => `<span title="${f.width} bit(s)">${esc(f.name)}=<b>${f.value}</b></span>`).join("")}</td><td>${esc(r.modules.join(", "))}</td></tr>`)
      .join("")}</tbody></table>`;
  }

  function composer(v) {
    const c = v.composer;
    let body;
    if (c.kind === "pins") body = pinModule(v);
    else if (c.kind === "interrupts") {
      body = c.interrupts.length
        ? `<table class="regs"><thead><tr><th>#</th><th>Módulo</th><th>ISR</th><th>Habilita</th><th>Bandera</th><th>Tipo</th></tr></thead><tbody>${c.interrupts.map((i) => `<tr><td>${i.order}</td><td>${esc(i.module)}</td><td><code>${esc(i.isr)}()</code></td><td><code>${esc(i.enable)}</code></td><td><code>${esc(i.flag)}</code></td><td>${i.peripheral ? "periférico (PEIE)" : "núcleo"}</td></tr>`).join("")}</tbody></table><p class="hint">Un PIC de gama media tiene un solo vector (0x0004): INTERRUPT_InterruptManager() revisa las banderas en este orden. En main() enciende GIE${v.composer.interrupts.some((i) => i.peripheral) ? " y PEIE" : ""}.</p>`
        : '<p class="empty">Ningún módulo tiene la interrupción habilitada. Actívala en el módulo (TMR0, EUSART…).</p>';
    } else if (composerTab === "registers") {
      body = registerTable(v.registers.filter((r) => r.modules.includes(c.id)));
    } else {
      body = `<form class="form" onsubmit="return false">${c.fields.map((f) => field(f, c.id)).join("")}</form>`;
    }
    const tabs = c.kind === "form" ? `<div class="tabs" role="tablist"><button role="tab" aria-selected="${composerTab === "easy"}" data-ctab="easy">Easy Setup</button><button role="tab" aria-selected="${composerTab === "registers"}" data-ctab="registers">Registers</button></div>` : "";
    return `<section class="composer"><header><h1>${esc(c.title)}</h1>${tabs}</header><div class="scroll" id="composer-scroll">${messages(c.messages)}${body}${info(c.info)}</div></section>`;
  }

  function pinModule(v) {
    if (!v.pinTable.length) return '<p class="empty">No hay patas en uso. Haz clic en la Grid View (fila GPIO) o en el encapsulado para agregar entradas y salidas.</p>';
    const can = (r, k) => r.can[k];
    return `<table class="pins"><thead><tr><th>Pata</th><th>Módulo</th><th>Función</th><th>Nombre</th><th>Salida</th><th>Inicio alto</th><th>Analógica</th><th>Pull-up</th><th>IOC</th></tr></thead><tbody>${v.pinTable
      .map((r) => `<tr><th scope="row">${esc(r.pin)}</th><td>${esc(r.module)}</td><td>${esc(r.function)}</td>
        <td><input class="name" data-target="PINS" data-key="${esc(r.pin)}.name" data-type="text" value="${esc(r.name)}" placeholder="IO_${esc(r.pin)}" spellcheck="false" aria-label="Nombre de ${esc(r.pin)}"></td>
        <td>${r.gpio ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.gpio" data-type="dir"${r.gpio === "out" ? " checked" : ""}${can(r, "output") ? "" : " disabled"} aria-label="${esc(r.pin)} como salida">` : ""}</td>
        <td>${r.gpio === "out" ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.start" data-type="bit"${r.start ? " checked" : ""} aria-label="${esc(r.pin)} empieza en alto">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "analog") ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.analog" data-type="bool"${r.analog ? " checked" : ""} aria-label="${esc(r.pin)} analógica">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "wpu") ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.wpu" data-type="bool"${r.wpu ? " checked" : ""} aria-label="Pull-up en ${esc(r.pin)}">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "ioc") ? `<select data-target="PINS" data-key="${esc(r.pin)}.ioc" data-type="select" aria-label="Interrupción por cambio en ${esc(r.pin)}"><option value="none"${r.ioc === "none" ? " selected" : ""}>no</option><option value="any"${r.ioc === "any" ? " selected" : ""}>cualquier cambio</option></select>` : ""}</td></tr>`)
      .join("")}</tbody></table><p class="hint">Las macros salen en pin_manager.h con el nombre elegido: LED_SetHigh(), LED_Toggle(), LED_GetValue()…</p>`;
  }

  function packageView(v) {
    const pins = v.package.pins;
    const half = Math.ceil(pins.length / 2);
    const left = pins.slice(0, half);
    const right = pins.slice(half).reverse();
    const pin = (p, side) => `<button class="pkg-pin ${p.state}${p.analog ? " analog" : ""}" data-pin="${esc(p.name)}" data-side="${side}" title="${esc([p.name, ...p.functions].join(" / "))}${p.use ? `\nUso: ${esc(p.use)}` : ""}"${p.power ? " disabled" : ""}>
      <span class="num">${p.pin}</span><span class="pname">${esc(p.name)}</span><span class="use">${esc(p.use || "")}</span></button>`;
    return `<aside class="package"><h2>Package View <small>${esc(v.package.name || "")}${v.package.source === "edc" && !/^PDIP/.test(v.package.name) ? " · orden del EDC" : ""}</small></h2>
      <div class="dip" style="--rows:${half}"><div class="side left">${left.map((p) => pin(p, "left")).join("")}</div><div class="body"><span>${esc(v.device.name)}</span></div><div class="side right">${right.map((p) => pin(p, "right")).join("")}</div></div>
      <ul class="legend"><li class="used">en uso</li><li class="analog">analógica</li><li class="conflict">conflicto</li><li class="power">alimentación</li></ul></aside>`;
  }

  function gridView(v) {
    const g = v.grid;
    const cols = g.ports.flatMap((p) => p.pins.map((x) => ({ port: p.id, ...x })));
    const head1 = g.ports.map((p) => `<th colspan="${p.pins.length}" class="port">${esc(p.title)}</th>`).join("");
    const head2 = cols.map((c) => `<th class="bit" title="${esc(c.name)}">${c.bit}</th>`).join("");
    const ICONS = { selected: "🔒", locked: "🔒", available: "🔓", conflict: "⚠" };
    const rows = g.rows
      .map((r, i) => `<tr><th scope="row" class="module">${esc(r.module)}</th><th scope="row" class="fn" title="${esc(r.label || "")}">${esc(r.fn)}</th>${cols
        .map((c) => {
          const s = r.cells[c.name];
          if (!s) return '<td class="none"></td>';
          const label = r.labels?.[c.name] ? `${r.labels[c.name]} en ${c.name}` : `${r.fn} en ${c.name}`;
          return r.action ? `<td class="${s}"><button data-grid="${i}" data-pin="${esc(c.name)}" aria-pressed="${s === "selected"}" aria-label="${esc(label)}" title="${esc(label)}">${ICONS[s]}</button></td>` : `<td class="${s}" title="${esc(label)}"><span aria-label="${esc(label)}">${ICONS[s]}</span></td>`;
        })
        .join("")}</tr>`)
      .join("");
    return `<div class="grid-wrap"><table class="grid"><thead><tr><th rowspan="2">Módulo</th><th rowspan="2">Función</th>${head1}</tr><tr>${head2}</tr></thead><tbody>${rows}</tbody></table></div>
      <p class="hint">🔓 disponible (clic para asignar) · 🔒 asignado · ⚠ conflicto. Sin PPS: cada función periférica tiene una sola pata posible.</p>`;
  }

  function bottom(v) {
    const n = v.messages.length;
    const tabs = [["grid", "Pin Manager: Grid View"], ["pins", "Pin Module"], ["registers", `Registers (${v.registers.length})`], ["notifications", `Notifications${n ? ` (${n})` : ""}`]];
    let body;
    if (bottomTab === "pins") body = pinModule(v);
    else if (bottomTab === "registers") body = registerTable(v.registers);
    else if (bottomTab === "notifications") body = messages(v.messages) || '<p class="empty">Sin avisos: la configuración es válida.</p>';
    else body = gridView(v);
    return `<section class="bottom"><div class="tabs" role="tablist">${tabs.map(([id, label]) => `<button role="tab" aria-selected="${bottomTab === id}" data-btab="${id}">${esc(label)}</button>`).join("")}</div><div class="scroll" id="bottom-scroll">${body}</div></section>`;
  }

  function render() {
    if (!view) return;
    const scrolls = {};
    for (const el of app.querySelectorAll(".scroll, .resources, .grid-wrap")) scrolls[el.id || el.className] = [el.scrollTop, el.scrollLeft];
    const focused = document.activeElement?.dataset?.key ? `[data-key="${document.activeElement.dataset.key}"]` : undefined;
    app.innerHTML = `${topbar(view)}<div class="workspace">${resources(view)}${composer(view)}${packageView(view)}</div>${bottom(view)}`;
    for (const el of app.querySelectorAll(".scroll, .resources, .grid-wrap")) {
      const s = scrolls[el.id || el.className];
      if (s) [el.scrollTop, el.scrollLeft] = s;
    }
    if (focused) app.querySelector(focused)?.focus();
  }

  function valueOf(el) {
    switch (el.dataset.type) {
      case "bool":
        return el.checked;
      case "bit":
        return el.checked ? 1 : 0;
      case "dir":
        return el.checked ? "out" : "in";
      case "number":
        return el.value === "" ? undefined : Number(el.value);
      case "select": {
        const n = Number(el.value);
        return el.value !== "" && !Number.isNaN(n) && String(n) === el.value ? n : el.value;
      }
      case "hz":
      case "time":
      case "text":
      default:
        return el.value.trim();
    }
  }

  function closePopover() {
    popover?.remove();
    popover = undefined;
  }

  function pinMenu(button) {
    closePopover();
    const name = button.dataset.pin;
    const p = view.package.pins.find((x) => x.name === name);
    const grid = view.grid.rows.map((r, i) => ({ r, i })).filter(({ r }) => r.action && r.cells[name]);
    if (!grid.length) return;
    popover = document.createElement("div");
    popover.className = "popover";
    popover.setAttribute("role", "menu");
    popover.innerHTML = `<p>${esc([p.name, ...p.functions].join(" / "))}</p>${grid.map(({ r, i }) => `<button role="menuitem" data-grid="${i}" data-pin="${esc(name)}">${r.cells[name] === "selected" ? "Quitar" : "Usar como"} ${esc(r.labels?.[name] || r.fn)}</button>`).join("")}`;
    document.body.appendChild(popover);
    const rect = button.getBoundingClientRect();
    popover.style.top = `${Math.min(window.innerHeight - popover.offsetHeight - 8, rect.bottom + 4)}px`;
    popover.style.left = `${Math.max(8, Math.min(window.innerWidth - popover.offsetWidth - 8, rect.left))}px`;
    popover.querySelector("button")?.focus();
  }

  document.addEventListener("click", (event) => {
    const t = event.target.closest("button, [data-select]");
    if (!t) {
      closePopover();
      return;
    }
    if (t.dataset.action === "generate" || t.dataset.action === "changeDevice") post({ type: t.dataset.action });
    else if (t.dataset.select) {
      post({ type: "select", id: t.dataset.select });
      composerTab = "easy";
      remember();
    } else if (t.dataset.add) post({ type: "add", id: t.dataset.add });
    else if (t.dataset.remove) post({ type: "remove", id: t.dataset.remove });
    else if (t.dataset.btab) {
      bottomTab = t.dataset.btab;
      remember();
      render();
    } else if (t.dataset.ctab) {
      composerTab = t.dataset.ctab;
      remember();
      render();
    } else if (t.dataset.grid !== undefined) {
      const row = view.grid.rows[Number(t.dataset.grid)];
      closePopover();
      if (row?.action) post({ type: "grid", action: row.action, pin: t.dataset.pin });
    } else if (t.classList.contains("pkg-pin")) {
      pinMenu(t);
      return;
    }
    if (!t.closest(".popover")) closePopover();
  });

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") closePopover();
  });

  document.addEventListener("change", (event) => {
    const el = event.target;
    if (el.dataset.action === "language") {
      post({ type: "language", value: el.value });
      return;
    }
    if (!el.dataset.target) return;
    if (el.dataset.type === "channel") {
      const values = [...app.querySelectorAll(`[data-type="channel"][data-key="${el.dataset.key}"]`)].filter((x) => x.checked).map((x) => Number(x.value));
      post({ type: "set", target: el.dataset.target, key: el.dataset.key, value: values });
      return;
    }
    post({ type: "set", target: el.dataset.target, key: el.dataset.key, value: valueOf(el), valueType: el.dataset.type });
  });

  window.addEventListener("message", (event) => {
    const m = event.data;
    if (m?.type === "view") {
      view = m.view;
      render();
    }
  });

  post({ type: "ready" });
})();
