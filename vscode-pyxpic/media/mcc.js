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
  // secciones plegadas del Composer y módulos plegados de la Grid View (como los ▼ de MCC)
  const closed = new Set(saved.closed || []);
  // campos de frecuencia en los que el usuario eligió "Otra frecuencia…"
  const customFreq = new Set();
  let popover;
  // ventanas angostas (< 900 px): la Package View se abre como panel sobre el Composer
  let showPackage = !!saved.showPackage;
  let isolatePins = !!saved.isolatePins;
  const hiddenGrid = new Set(saved.hiddenGrid || []);
  let gridOptions = false;

  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const post = (m) => vscode.postMessage(m);
  const remember = () => vscode.setState({ bottomTab, composerTab, closed: [...closed], showPackage, isolatePins, hiddenGrid: [...hiddenGrid] });
  const level = (l) => (l === "error" ? "error" : l === "warning" ? "warning" : "info");
  // íconos dibujados con el mismo trazo que los candados de la Grid View (no emoji ni glifos Unicode)
  const PATHS = {
    x: '<path d="M4 4l8 8M12 4l-8 8"/>',
    plus: '<path d="M8 3v10M3 8h10"/>',
    check: '<path d="M3 8.5l3 3 7-7"/>',
    reset: '<path d="M3 3v4h4"/><path d="M3.5 7A5 5 0 1 1 4.6 11.4"/>',
    package: '<path d="M2.5 5L8 2l5.5 3v6L8 14l-5.5-3z"/><path d="M2.5 5L8 8l5.5-3M8 8v6"/>',
    external: '<path d="M9 3h4v4M13 3L7 9"/><path d="M11 9.5V13H3V5h3.5"/>',
    chevronDown: '<path d="M4 6l4 4 4-4"/>',
    chevronRight: '<path d="M6 4l4 4-4 4"/>',
    error: '<circle cx="8" cy="8" r="6"/><path d="M6 6l4 4M10 6l-4 4"/>',
    warning: '<path d="M8 2.2L14.5 13.5h-13z"/><path d="M8 6.5v3M8 11.6v.2"/>',
    info: '<circle cx="8" cy="8" r="6"/><path d="M8 7.2v4M8 4.8v.2"/>',
    dash: '<path d="M4 8h8"/>',
  };
  const icon = (name, cls = "") => `<svg class="ic ${cls}" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">${PATHS[name]}</svg>`;
  const ICON = { error: icon("error"), warning: icon("warning"), info: icon("info") };

  function topbar(v) {
    const errors = v.messages.filter((m) => m.level === "error").length;
    const warnings = v.messages.filter((m) => m.level === "warning").length;
    const status = errors ? `${errors} error(es)` : warnings ? `${warnings} aviso(s)` : "Configuración válida";
    return `<header class="topbar">
      <div class="brand"><strong>PyxPic Code Configurator</strong><span>${esc(v.folder || "")}</span></div>
      <div class="device-group">
        <button class="chip-button" data-action="changeDevice" title="Cambiar de PIC">${esc(v.device.name)}<small>${esc(v.device.arch)} · ${v.device.memory?.program_words || "?"} palabras</small></button>
        <span class="badge ${v.device.pyxpic ? "ok" : "xc8"}" title="${v.device.pyxpic ? "PyxPic tiene Device Pack de este PIC" : "PyxPic todavía no compila este PIC; el código es para XC8"}">${v.device.pyxpic ? "PyxPic + XC8" : "solo XC8"}</span>
        <button class="pack-button" data-action="packs" aria-label="Device Family Pack: ${esc(v.device.source?.pack || "ninguno")}" title="De este .atpack salen registros, patas, fusibles y periféricos${v.device.source ? `: ${esc(v.device.source.path)}` : ""}. Oscilador: ${esc(v.device.oscillator)}">${icon("package")}<span class="label">${esc(v.device.source?.pack || "Device Family Packs")}</span></button>
        ${v.device.docs?.datasheet ? `<button class="link-button" data-url="${esc(v.device.docs.datasheet.url)}" title="${esc(v.device.docs.datasheet.title)}">Datasheet${icon("external")}</button>` : ""}
        ${v.device.docs?.errata?.length ? `<button class="link-button errata" data-url="${esc(v.device.docs.errata[0].url)}" title="${esc(v.device.docs.errata.map((e) => e.title).join(" · "))}">Erratas (${v.device.docs.errata.length})${icon("external")}</button>` : ""}
      </div>
      <div class="actions">
        <label class="lang"><span class="label">Destino</span> <select data-action="destination" aria-label="Destino del código generado">${v.destinations.map(({ id, label, languages }) => `<option value="${id}"${languages.includes(v.language) ? " selected" : ""}>${label}</option>`).join("")}</select></label>
        <label class="lang"><span class="label">Lenguaje</span> <select data-action="language" aria-label="Lenguaje del código generado">${v.destinations.find(({ languages }) => languages.includes(v.language)).languages.map((value) => `<option value="${value}"${v.language === value ? " selected" : ""}>${{ c: "C (MCC)", asm: "ASM", basic: "BASIC", python: "Python" }[value]}</option>`).join("")}</select></label>
        <button class="status ${errors ? "error" : warnings ? "warning" : "ok"}" data-btab="notifications" title="Ver Notifications">${errors ? ICON.error : warnings ? ICON.warning : icon("check")}<span role="status">${status}</span></button>
        <button class="link-button pkg-toggle" data-toggle-package="1" aria-controls="package-view" aria-expanded="${showPackage}" title="Mostrar u ocultar la Package View">${icon("package")}<span class="label">Encapsulado</span></button>
        <button class="link-button reset-all" data-reset-all="1" title="Reloj y fusibles seguros, sin patas ni periféricos">${icon("reset")}<span class="label">Restablecer todo…</span></button>
        <button class="primary" data-action="generate" title="Escribir el código en la carpeta del proyecto">Generate</button>
      </div>
    </header>`;
  }

  function resources(v) {
    const project = v.resources.project;
    const group = (name) => project.filter((r) => r.group === name);
    const item = (r) => `<li class="res${v.selected === r.id ? " active" : ""}"><button class="res-name" data-select="${esc(r.id)}">${esc(r.title)}${r.errors ? `<span class="dot error" title="${r.errors} error(es)"></span>` : ""}${r.count ? `<span class="count">${r.count}</span>` : ""}</button>${r.fixed ? "" : `<button class="icon" data-remove="${esc(r.id)}" title="Quitar ${esc(r.title)}" aria-label="Quitar ${esc(r.title)}">${icon("x")}</button>`}</li>`;
    return `<aside class="resources">
      <section><h2>Project Resources</h2>
        <h3>System</h3><ul>${group("System").map(item).join("")}</ul>
        <h3>Peripherals</h3><ul>${group("Peripherals").map(item).join("") || '<li class="empty">Agrega periféricos desde Device Resources.</li>'}</ul>
      </section>
      <section><h2>Device Resources</h2>
        ${v.resources.device.map((g) => `<details open><summary>${esc(g.group)}</summary><ul>${g.items.map((i) => `<li class="res${i.added ? " added" : ""}${i.unsupported ? " unsupported" : ""}"><span class="res-name" title="${esc(i.unsupported || "")}">${esc(i.title)}</span>${i.added ? '<span class="tick" title="Agregado">' + icon("check") + '</span>' : i.unsupported ? '<span class="tick" title="' + esc(i.unsupported) + '">' + icon("dash") + '</span>' : `<button class="icon add" data-add="${esc(i.id)}" title="Agregar ${esc(i.title)}" aria-label="Agregar ${esc(i.title)}">${icon("plus")}</button>`}</li>`).join("")}</ul></details>`).join("")}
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
      case "toggle":
        // un bit de configuración ON/OFF: casilla con su descripción, como en MCC
        return `<label class="field check" title="${esc(f.hint || "")}"><input type="checkbox" ${data} data-on="${esc(f.on)}" data-off="${esc(f.off)}"${f.value ? " checked" : ""}><span>${esc(f.label)}</span></label>`;
      case "number":
        control = `<input id="${id}" type="number" ${data} value="${esc(f.value)}"${f.min !== undefined ? ` min="${f.min}"` : ""}${f.max !== undefined ? ` max="${f.max}"` : ""} step="any">`;
        break;
      case "time":
        control = `<input id="${id}" ${data} value="${esc(f.value)}" placeholder="1ms, 250us, 2s" spellcheck="false">`;
        break;
      case "freq": {
        // lista con todas las frecuencias válidas del modo; "Otra frecuencia…" abre un campo para escribir una propia
        const listed = f.options.some((o) => Number(o.value) === Number(f.value));
        const custom = customFreq.has(f.key) || !listed;
        const select = `<select id="${id}" data-target="${esc(target)}" data-key="${esc(f.key)}" data-type="freqSelect">${f.options.map((o) => `<option value="${esc(o.value)}"${!custom && Number(o.value) === Number(f.value) ? " selected" : ""}>${esc(o.label)}</option>`).join("")}<option value="__other"${custom ? " selected" : ""}>Otra frecuencia…</option></select>`;
        const input = custom ? `<input class="freq-other" data-target="${esc(target)}" data-key="${esc(f.key)}" data-type="hz" value="${esc(f.display)}" placeholder="7.3728MHz, 32.768kHz" spellcheck="false" aria-label="${esc(f.label)}: otra frecuencia">` : "";
        control = `<div class="freq">${select}${input}</div>`;
        break;
      }
      case "hz":
        control = `<input id="${id}" ${data} value="${esc(f.value)}" placeholder="20MHz, 32.768kHz, 4000000" spellcheck="false"${f.options ? ` list="${id}-list"` : ""}>${f.options ? `<datalist id="${id}-list">${f.options.map((o) => `<option value="${esc(o.value)}">${esc(o.label)}</option>`).join("")}</datalist>` : ""}`;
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

  /** Los campos agrupados por `{ section }`: cada grupo es una sección plegable (▼ OSCILADOR, ▼ WDT...). */
  function sections(fields) {
    const groups = [{ title: undefined, fields: [] }];
    for (const f of fields) {
      if (f.section) groups.push({ title: f.section, fields: [] });
      else groups.at(-1).fields.push(f);
    }
    return groups.filter((g) => g.fields.length || g.title);
  }

  /**
   * Los valores calculados, en tarjetas por tema (Reloj, Alimentación, Componentes externos...): el valor arriba, el
   * detalle debajo y la cita del datasheet aparte, como etiqueta. Los módulos sin grupo van en "Valores calculados".
   */
  function info(list) {
    if (!list?.length) return "";
    const groups = new Map();
    for (const i of list) {
      const g = i.group || "Valores calculados";
      if (!groups.has(g)) groups.set(g, []);
      groups.get(g).push(i);
    }
    const item = (i) => `<div class="metric${i.emphasis ? " emphasis" : ""}${i.level ? ` ${level(i.level)}` : ""}">
        <dt>${esc(i.label)}</dt>
        <dd><span class="value${i.mono ? " mono" : ""}">${esc(i.value)}</span>${i.detail ? `<span class="detail">${i.tab ? `<button class="link" data-btab="${esc(i.tab)}">${esc(i.detail)}</button>` : esc(i.detail)}</span>` : ""}${i.source ? `<span class="source" title="Dato del datasheet">${esc(i.source)}</span>` : ""}</dd>
      </div>`;
    return `<div class="info-cards">${[...groups].map(([g, items]) => `<section class="info-card"><h3>${esc(g)}</h3><dl>${items.map(item).join("")}</dl></section>`).join("")}</div>`;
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
      // PIC18: prioridades (IPEN); cada interrupción con bit IP elige vector alto o bajo
      const prio = c.priority;
      const usePrio = prio?.enabled;
      const level = (i) => !usePrio ? (i.peripheral ? "periférico (PEIE)" : "núcleo")
        : i.canLow ? `<select data-action="irq-level" data-isr="${esc(i.isr)}" aria-label="Prioridad de ${esc(i.isr)}"><option value="high"${i.level !== "low" ? " selected" : ""}>Alta (0x0008)</option><option value="low"${i.level === "low" ? " selected" : ""}>Baja (0x0018)</option></select>`
        : "Alta (fija)";
      const toggle = prio ? `<label class="field check"><input type="checkbox" data-action="irq-priority"${usePrio ? " checked" : ""}> <span>Usar prioridades alta/baja (RCON.IPEN): dos vectores, GIEH y GIEL</span></label>` : "";
      const hint = usePrio
        ? "INTERRUPT_InterruptManagerHigh() atiende el vector 0x0008 e INTERRUPT_InterruptManagerLow() el 0x0018. En main() enciende GIEH (y GIEL si hay alguna de baja)."
        : c.arch === "pic18"
          ? `Sin prioridades el PIC18 usa un solo vector (0x0008), como la gama media. En main() enciende GIE${c.interrupts.some((i) => i.peripheral) ? " y PEIE" : ""}.`
          : `Un PIC de gama media tiene un solo vector (0x0004): INTERRUPT_InterruptManager() revisa las banderas en este orden. En main() enciende GIE${c.interrupts.some((i) => i.peripheral) ? " y PEIE" : ""}.`;
      body = toggle + (c.interrupts.length
        ? `<table class="regs"><thead><tr><th>#</th><th>Módulo</th><th>ISR</th><th>Habilita</th><th>Bandera</th><th>${usePrio ? "Prioridad" : "Tipo"}</th></tr></thead><tbody>${c.interrupts.map((i) => `<tr><td>${i.order}</td><td>${esc(i.module)}</td><td><code>${esc(i.isr)}()</code></td><td><code>${esc(i.enable)}</code></td><td><code>${esc(i.flag)}</code></td><td>${level(i)}</td></tr>`).join("")}</tbody></table><p class="hint">${hint}</p>`
        : '<p class="empty">Ningún módulo tiene la interrupción habilitada. Actívala en el módulo (TMR0, EUSART…).</p>');
    } else if (composerTab === "registers") {
      body = registerTable(v.registers.filter((r) => r.modules.includes(c.id)));
    } else {
      body = `<form class="form" onsubmit="return false">${sections(c.fields).map((g) => (g.title ? `<details class="group"${closed.has(`${c.id}:${g.title}`) ? "" : " open"} data-group="${esc(`${c.id}:${g.title}`)}"><summary>${esc(g.title)}</summary><div class="group-body">${g.fields.map((f) => field(f, c.id)).join("")}</div></details>` : g.fields.map((f) => field(f, c.id)).join(""))).join("")}</form>`;
    }
    const tabs = c.kind === "form" ? `<div class="tabs" role="tablist"><button role="tab" aria-selected="${composerTab === "easy"}" data-ctab="easy">Easy Setup</button><button role="tab" aria-selected="${composerTab === "registers"}" data-ctab="registers">Registers</button></div>` : "";
    return `<section class="composer"><header><h1>${esc(c.title)}</h1>${tabs}<button class="reset" data-reset="${esc(c.id)}" title="Volver ${esc(c.title)} a sus valores por omisión" aria-label="Restablecer ${esc(c.title)}">${icon("reset")}<span>Restablecer</span></button>${c.manual ? `<button class="help" data-url="${esc(c.manual.url)}" title="Manual de referencia: ${esc(c.manual.title)}" aria-label="Ayuda: ${esc(c.manual.title)}">?</button>` : ""}</header><div class="scroll" id="composer-scroll">${messages(c.messages)}${c.id === "SYSTEM" ? `${info(c.info)}${body}` : `${body}${info(c.info)}`}</div></section>`;
  }

  function pinModule(v) {
    if (!v.pinTable.length) return '<p class="empty">No hay patas en uso. Haz clic en la Grid View (fila GPIO) o en el encapsulado para agregar entradas y salidas.</p>';
    const can = (r, k) => r.can[k];
    return `<table class="pins"><thead><tr><th>Pata</th><th>Módulo</th><th>Función</th><th>Nombre</th><th>Salida</th><th>Inicio alto</th><th>Analógica</th><th>Pull-up</th><th>IOC</th><th><span class="sr-only">Quitar</span></th></tr></thead><tbody>${v.pinTable
      .map((r) => `<tr><th scope="row">${esc(r.pin)}</th><td>${esc(r.module)}</td><td>${esc(r.function)}</td>
        <td><input class="name" data-target="PINS" data-key="${esc(r.pin)}.name" data-type="text" value="${esc(r.name)}" placeholder="IO_${esc(r.pin)}" spellcheck="false" aria-label="Nombre de ${esc(r.pin)}"></td>
        <td>${r.gpio ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.gpio" data-type="dir"${r.gpio === "out" ? " checked" : ""}${can(r, "output") ? "" : " disabled"} aria-label="${esc(r.pin)} como salida">` : ""}</td>
        <td>${r.gpio === "out" ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.start" data-type="bit"${r.start ? " checked" : ""} aria-label="${esc(r.pin)} empieza en alto">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "analog") ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.analog" data-type="bool"${r.analog ? " checked" : ""} aria-label="${esc(r.pin)} analógica">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "wpu") ? `<input type="checkbox" data-target="PINS" data-key="${esc(r.pin)}.wpu" data-type="bool"${r.wpu ? " checked" : ""} aria-label="Pull-up en ${esc(r.pin)}">` : ""}</td>
        <td>${r.gpio === "in" && can(r, "ioc") ? `<select data-target="PINS" data-key="${esc(r.pin)}.ioc" data-type="select" aria-label="Interrupción por cambio en ${esc(r.pin)}"><option value="none"${r.ioc === "none" ? " selected" : ""}>no</option><option value="any"${r.ioc === "any" ? " selected" : ""}>cualquier cambio</option></select>` : ""}</td>
        <td><button class="icon free-pin" data-free-pin="${esc(r.pin)}" title="Dejar de usar ${esc(r.pin)}" aria-label="Dejar de usar ${esc(r.pin)}">${icon("x")}</button></td></tr>`)
      .join("")}</tbody></table><p class="hint">Las macros salen en pin_manager.h con el nombre elegido: LED_SetHigh(), LED_Toggle(), LED_GetValue()… Para dejar de usar una pata: el botón Quitar de su fila, o clic en la pata del encapsulado → «Liberar esta pata».</p>`;
  }

  // candados de la Grid View, dibujados (no emojis) como los de MCC: abierto azul = disponible, cerrado verde = asignado
  const LOCK_OPEN = '<svg class="lock" viewBox="0 0 16 16" aria-hidden="true"><path d="M5 7V5a3 3 0 0 1 5.8-1.1" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><rect x="3" y="7" width="10" height="7" rx="1.5" fill="currentColor"/></svg>';
  const LOCK_CLOSED = '<svg class="lock" viewBox="0 0 16 16" aria-hidden="true"><path d="M5 7V5a3 3 0 0 1 6 0v2" fill="none" stroke="currentColor" stroke-width="1.6"/><rect x="3" y="7" width="10" height="7" rx="1.5" fill="currentColor"/></svg>';
  const WARN = '<svg class="lock" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.5 15 14H1z" fill="currentColor"/><path d="M8 6v4M8 11.6v.4" stroke="var(--bg)" stroke-width="1.6" stroke-linecap="round"/></svg>';
  const LOCKS = { selected: LOCK_CLOSED, locked: LOCK_CLOSED, available: LOCK_OPEN, conflict: WARN };

  /** El encapsulado dibujado: cuerpo con muesca y punto de la pata 1, cajas de patas con su número y el nombre afuera. */
  function packageView(v) {
    const pins = v.package.pins;
    const half = Math.ceil(pins.length / 2);
    const left = pins.slice(0, half);
    const right = pins.slice(half).reverse();
    const pin = (p, side) => {
      const title = `${[p.name, ...p.functions].join(" / ")}${p.use ? `\nUso: ${p.use}` : ""}`;
      // polaridad de la alimentación en todos los encapsulados: VDD (+) en rojo, VSS (-) en negro; NC en gris
      const kind = /^A?VDD|^VUSB/.test(p.name) ? " pwr" : /^A?VSS/.test(p.name) ? " gnd" : p.name === "NC" ? " nc" : "";
      const label = `<span class="pname${kind}">${esc(p.name)}</span>`;
      const box = `<span class="pbox" aria-hidden="true" data-n="${p.pin}"></span>`;
      return `<button class="pkg-pin ${side} ${p.state}${p.analog ? " analog" : ""}${kind}" data-pin="${esc(p.name)}" title="${esc(title)}" aria-label="Pata ${p.pin}: ${esc(p.name)}${p.use ? `, ${esc(p.use)}` : ""}"${p.power ? " disabled" : ""}>${side === "left" || side === "top" ? label + box : box + label}</button>`;
    };
    const nums = (list, side) => list.map((p) => `<span class="pnum ${side}">${p.pin}</span>`).join("");
    // solo los encapsulados con datos válidos de este PIC; con uno solo se muestra su nombre, sin selector
    const choices = v.package.choices || [];
    const option = (c) => `<option${c === v.package.name ? " selected" : ""}>${esc(c)}</option>`;
    const name = choices.length > 1
      ? `<select class="pkg-select" data-action="package" aria-label="Encapsulado" title="Encapsulados con datos del datasheet para ${esc(v.device.name)}">${choices.map(option).join("")}</select>`
      : `<small>${esc(v.package.name || "")}${v.package.source === "edc" && !/^PDIP/.test(v.package.name) ? " · orden del EDC" : ""}</small>`;
    const head = `<h2 class="pkg-title"><span>Package View</span>${name}</h2>`;
    const legend = '<ul class="legend"><li class="used">en uso</li><li class="analog">analógica</li><li class="conflict">conflicto</li><li class="vdd">VDD (+)</li><li class="vss">VSS (−)</li><li class="free">libre</li></ul>';
    const origin = v.package.origin ? ` title="${esc(v.package.origin)}"` : "";
    if (v.package.layout?.kind === "quad") return `<aside class="package" id="package-view"${origin}>${head}${quad(v, pin)}${legend}</aside>`;
    return `<aside class="package" id="package-view"${origin}>${head}
      <div class="chip" style="--rows:${half}">
        <div class="pins left">${left.map((p) => pin(p, "left")).join("")}</div>
        <div class="chip-body"><span class="notch"></span><span class="dot"></span>
          <div class="nums left">${nums(left, "left")}</div><div class="chip-name"><strong>PyxPic</strong><span>${esc(v.device.name)}</span></div><div class="nums right">${nums(right, "right")}</div></div>
        <div class="pins right">${right.map((p) => pin(p, "right")).join("")}</div>
      </div>
      ${legend}</aside>`;
  }

  /**
   * QFN/TQFP/PLCC: patas en los 4 lados, en sentido antihorario desde arriba del lado izquierdo (en PLCC la 1 queda en el
   * centro del lado de arriba). Arriba y abajo los nombres van en vertical.
   */
  function quad(v, pin) {
    const { side: n, offset } = v.package.layout;
    const total = n * 4;
    const byNumber = new Map(v.package.pins.map((p) => [p.pin, p]));
    const at = (i) => byNumber.get(((offset + i) % total) + 1);
    const range = (a, b) => Array.from({ length: b - a }, (_, i) => at(a + i));
    const left = range(0, n);
    const bottom = range(n, 2 * n);
    const right = range(2 * n, 3 * n).reverse();
    const top = range(3 * n, 4 * n).reverse();
    const nums = (list, side) => list.map((p) => `<span class="qnum ${side}">${p.pin}</span>`).join("");
    // el punto de la pata 1: arriba a la izquierda en QFN/TQFP, en el centro de arriba en PLCC
    const first = top.findIndex((p) => p.pin === 1);
    const dot = first >= 0 ? `left:calc(var(--pad) + (${first} + .5) * var(--q) - 3px);top:14px` : "left:16px;top:calc(var(--pad) + 5px)";
    // con 10 o más patas por lado el paso baja para que los nombres de los lados quepan en el panel; con 15 o más
    // (PLCC68, TQFP64/80) baja otra vez y, si aún no cabe, fitQuad() reduce el dibujo entero
    // TQFP: patas largas con su número dentro; QFN: pads al borde del cuerpo y almohadilla central; PLCC: como estaba
    const pkgName = v.package.name || "";
    const type = /^L?T?QFP/i.test(pkgName) ? "tqfp" : /^[UV]?QFN/i.test(pkgName) ? "qfn" : "plcc";
    const title = type === "plcc"
      ? `<strong>PyxPic</strong><span>${esc(v.device.name)}</span>`
      : `<strong>${esc(v.device.name)}</strong><span>${total}-Pin ${esc(pkgName.replace(/\d+$/, ""))}</span><span class="sub">TOP VIEW</span>`;
    return `<div class="quad ${type}${n >= 15 ? " dense xdense" : n >= 10 ? " dense" : ""}" data-n="${n}">
        <div class="qside top">${top.map((p) => pin(p, "top")).join("")}</div>
        <div class="qside left">${left.map((p) => pin(p, "left")).join("")}</div>
        <div class="qbody"><span class="dot" data-style="${dot}"></span>
          <div class="qnums top">${nums(top, "top")}</div><div class="qnums left">${nums(left, "left")}</div>
          ${type === "qfn" ? '<div class="epad"><span>Exposed Pad</span></div>' : ""}<div class="chip-name quad-name">${title}</div>
          <div class="qnums right">${nums(right, "right")}</div><div class="qnums bottom">${nums(bottom, "bottom")}</div></div>
        <div class="qside right">${right.map((p) => pin(p, "right")).join("")}</div>
        <div class="qside bottom">${bottom.map((p) => pin(p, "bottom")).join("")}</div>
      </div>`;
  }

  const rowKey = (r) => JSON.stringify([r.module, r.fn, r.dir, r.label]);

  function gridControls(g) {
    const option = (key, label) => `<label class="grid-filter"><input type="checkbox" data-grid-visibility="${esc(key)}"${hiddenGrid.has(key) ? "" : " checked"}> ${esc(label)}</label>`;
    const ports = g.ports.map((p) => option(`port:${p.id}`, p.title)).join("");
    const rows = g.rows.map((r) => option(rowKey(r), [r.module, r.fn, r.dir].filter(Boolean).join(" · "))).join("");
    return `<div class="grid-controls">
      <label class="grid-filter"><input type="checkbox" data-action="isolate-pins"${isolatePins ? " checked" : ""}> Solo pines configurados</label>
      <details class="grid-options"${gridOptions ? " open" : ""}><summary>Filas y puertos</summary>
        <fieldset><legend>Puertos</legend>${ports}</fieldset>
        <fieldset><legend>Filas</legend>${rows}</fieldset>
        <button data-action="grid-show-all">Mostrar todo</button>
      </details>
    </div>`;
  }

  /** Pin Manager: Grid View con puertos y módulos plegables. */
  function gridView(v) {
    const g = v.grid;
    const used = new Set(g.used);
    const eligible = isolatePins
      ? g.ports.map((p) => ({ ...p, pins: p.pins.filter(({ name }) => used.has(name)) })).filter((p) => p.pins.length)
      : g.ports;
    const ports = eligible.filter((p) => !hiddenGrid.has(`port:${p.id}`)).map((p) => {
      const folded = closed.has(`grid-port:${p.id}`);
      return { ...p, folded, columns: folded ? [{}] : p.pins };
    });
    const cols = ports.flatMap((p) => p.columns);
    const visiblePins = ports.flatMap((p) => p.pins);
    const filter = gridControls(g);
    if (!eligible.length) return `${filter}<p class="empty">Sin pines de puerto configurados.</p>`;
    if (!cols.length) return `${filter}<p class="empty">No hay puertos visibles.</p>`;
    const pinNo = cols.map((c) => `<th class="pin-no" title="${esc(c.name)}">${c.pin ?? ""}</th>`).join("");
    const portRow = ports.map((p) => `<th colspan="${p.columns.length}" class="port"><button class="fold port-fold" data-fold="grid-port:${esc(p.id)}" aria-expanded="${!p.folded}">${esc(p.title)} ${icon(p.folded ? "chevronRight" : "chevronDown")}</button></th>`).join("");
    const bitRow = cols.map((c) => `<th class="bit" title="${esc(c.name)}">${c.bit ?? ""}</th>`).join("");
    // filas agrupadas por módulo: la celda del módulo abarca sus funciones y se pliega con ▼
    const groups = [];
    g.rows.forEach((r, i) => {
      if (hiddenGrid.has(rowKey(r))) return;
      if (isolatePins && !visiblePins.some(({ name }) => r.cells[name] && r.cells[name] !== "available")) return;
      const last = groups.at(-1);
      if (last && last.module === r.module) last.rows.push({ r, i });
      else groups.push({ module: r.module, rows: [{ r, i }] });
    });
    const cell = (r, i, c) => {
      const s = r.cells[c.name];
      if (!s || (isolatePins && s === "available")) return '<td class="none"></td>';
      const what = rowName(r, c.name);
      const label = `${r.module} ${what} en ${c.name}: ${{ selected: "asignado", locked: "asignado", available: "disponible", conflict: "conflicto" }[s]}`;
      if (r.cellActions?.[c.name]) {
        return `<td class="${s}"><button data-cell-row="${i}" data-pin="${esc(c.name)}" aria-pressed="${s === "selected"}" aria-label="${esc(label)}" title="${esc(label)}">${LOCKS[s]}</button></td>`;
      }
      return r.action
        ? `<td class="${s}"><button data-grid="${i}" data-pin="${esc(c.name)}" aria-pressed="${s === "selected"}" aria-label="${esc(label)}" title="${esc(label)}">${LOCKS[s]}</button></td>`
        : `<td class="${s}" title="${esc(label)}">${LOCKS[s]}</td>`;
    };
    const body = groups.map((grp) => {
      const key = `grid:${grp.module}`;
      const folded = closed.has(key);
      // el nombre abre la configuración del módulo en el Composer; la flecha pliega sus filas
      const target = { "Pin Module": "PINS", OSC: "SYSTEM", RESET: "SYSTEM", Programming: "SYSTEM" }[grp.module] || grp.module;
      const head = `<th scope="rowgroup" class="module" rowspan="${folded ? 1 : grp.rows.length}"><span class="module-head"><button class="module-link" data-select="${esc(target)}" title="Configurar ${esc(grp.module)}">${esc(grp.module)}</button><button class="fold" data-fold="${esc(key)}" aria-expanded="${!folded}" aria-label="${folded ? "Mostrar" : "Ocultar"} las filas de ${esc(grp.module)}">${icon(folded ? "chevronRight" : "chevronDown")}</button></span></th>`;
      if (folded) return `<tr class="folded">${head}<td class="fn" colspan="2">${grp.rows.length} función(es)</td>${cols.map(() => '<td class="none"></td>').join("")}</tr>`;
      return grp.rows.map(({ r, i }, n) => `<tr>${n ? "" : head}<td class="fn" title="${esc(r.label || "")}">${esc(r.fn)}</td><td class="dir">${esc(r.dir || "")}</td>${cols.map((c) => cell(r, i, c)).join("")}</tr>`).join("");
    }).join("");
    return `${filter}<div class="grid-wrap"><table class="grid"><thead>
        <tr><th colspan="2" class="pkg-head">Package: <b>${esc(v.package.name || "")}</b></th><th class="pin-no-label">Pin No:</th>${pinNo}</tr>
        <tr><th rowspan="2" class="col-head">Module</th><th rowspan="2" class="col-head">Function</th><th rowspan="2" class="col-head">Direction</th>${portRow}</tr>
        <tr>${bitRow}</tr></thead><tbody>${body}</tbody></table></div>
      <p class="hint legend-row">${isolatePins ? "" : `<span class="available">${LOCK_OPEN}</span> disponible (clic para asignar) `}<span class="selected">${LOCK_CLOSED}</span> asignado <span class="conflict">${WARN}</span> conflicto.</p>`;
  }

  function configBits(v) {
    return v.configBits.map((w) => `<h3 class="word">${esc(w.name)} <code>${esc(w.address)}</code> = <code>${esc(w.value)}</code> · <code>${esc(w.binary)}</code></h3>
      <table class="regs"><thead><tr><th>Ajuste</th><th>Valor</th><th>Hex</th><th>Binario</th><th>Descripción</th></tr></thead><tbody>${w.settings.map((s) => `<tr><th scope="row"><code>${esc(s.field)}</code></th><td><code>${esc(s.value)}</code></td><td><code>${esc(s.hex)}</code></td><td><code>${esc(s.binary)}</code></td><td>${esc(s.desc)}</td></tr>`).join("")}</tbody></table>`).join("");
  }

  function bottom(v) {
    const n = v.messages.length;
    const tabs = [["notifications", `Notifications${n ? ` (${n})` : ""}`], ["config", "Configuration Bits"], ["registers", `Registers (${v.registers.length})`], ["pins", "Pin Module"], ["grid", "Pin Manager: Grid View"]];
    let body;
    if (bottomTab === "pins") body = pinModule(v);
    else if (bottomTab === "registers") body = registerTable(v.registers);
    else if (bottomTab === "config") body = configBits(v);
    else if (bottomTab === "notifications") body = messages(v.messages) || '<p class="empty">Sin avisos: la configuración es válida.</p>';
    else body = gridView(v);
    return `<section class="bottom"><div class="tabs" role="tablist">${tabs.map(([id, label]) => `<button role="tab" aria-selected="${bottomTab === id}" data-btab="${id}">${esc(label)}</button>`).join("")}</div><div class="scroll" id="bottom-scroll">${body}</div></section>`;
  }

  function render() {
    if (!view) return;
    const scrolls = {};
    for (const el of app.querySelectorAll(".scroll, .resources, .grid-wrap")) scrolls[el.id || el.className] = [el.scrollTop, el.scrollLeft];
    const { key, action, fold, gridVisibility } = document.activeElement?.dataset || {};
    const focused = fold ? `[data-fold="${CSS.escape(fold)}"]`
      : gridVisibility ? `[data-grid-visibility="${CSS.escape(gridVisibility)}"]`
      : key ? `[data-key="${key}"]`
      : ["destination", "language", "isolate-pins", "grid-show-all"].includes(action) ? `[data-action="${action}"]` : undefined;
    app.classList.toggle("show-package", showPackage);
    app.innerHTML = `${topbar(view)}<div class="workspace">${resources(view)}${composer(view)}${packageView(view)}</div>${bottom(view)}`;
    for (const el of app.querySelectorAll(".scroll, .resources, .grid-wrap")) {
      const s = scrolls[el.id || el.className];
      if (s) [el.scrollTop, el.scrollLeft] = s;
    }
    if (focused) app.querySelector(focused)?.focus();
    applyQuadStyles();
    fitQuad();
  }

  /**
   * La política del panel (style-src sin 'unsafe-inline') ignora los atributos style="" escritos en el HTML: el número de
   * patas por lado (--n) y el punto de la pata 1 se aplican desde aquí, con la API de estilos, que sí se permite.
   */
  function applyQuadStyles() {
    for (const el of app.querySelectorAll("[data-n]")) el.style.setProperty("--n", el.dataset.n);
    for (const el of app.querySelectorAll("[data-style]")) el.style.cssText = el.dataset.style;
  }

  /**
   * TQFP80/PLCC68: si el dibujo no cabe en el ancho del panel, se reduce entero (nombres de los lados incluidos), pero no
   * por debajo del 85 % para que los nombres se lean; lo que sobre se ve desplazando el panel.
   */
  function fitQuad() {
    const quadEl = app.querySelector(".package .quad");
    if (!quadEl || !quadEl.offsetParent) return;
    quadEl.style.zoom = "";
    const parent = getComputedStyle(quadEl.parentElement);
    const room = quadEl.parentElement.clientWidth - parseFloat(parent.paddingLeft) - parseFloat(parent.paddingRight);
    const width = quadEl.offsetWidth;
    if (room > 0 && width > room) quadEl.style.zoom = String(Math.max(0.85, room / width));
  }
  window.addEventListener("resize", fitQuad);

  function valueOf(el) {
    switch (el.dataset.type) {
      case "bool":
        return el.checked;
      case "toggle":
        return el.checked ? el.dataset.on : el.dataset.off;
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

  /** Lo que hace una fila de la Grid View en una pata: "GPIO de salida", "AN3 (ADC)", "TX". */
  function rowName(r, pin) {
    if (r.action?.kind === "gpio") return `GPIO de ${r.dir === "output" ? "salida" : "entrada"}`;
    if (r.labels?.[pin]) return `${r.labels[pin]} (${r.module})`;
    return r.fn;
  }

  function closePopover() {
    popover?.remove();
    popover = undefined;
  }

  function pinMenu(button) {
    closePopover();
    const name = button.dataset.pin;
    const p = view.package.pins.find((x) => x.name === name);
    // todas las funciones de la pata: GPIO, canal del ADC, cada periférico que la usa y lo que depende de System
    const options = p.options || [];
    if (!options.length) return;
    popover = document.createElement("div");
    popover.className = "popover";
    popover.setAttribute("role", "menu");
    popover.innerHTML = `<p>${esc([p.name, ...p.functions].join(" / "))}${p.use ? ` · en uso: ${esc(p.use)}` : ""}</p>${options.map((o, i) => `${i > 0 && !o.danger && options[i - 1].danger ? '<hr role="separator">' : ""}<button role="menuitem" class="${o.active ? "active" : ""}${o.danger ? " danger" : ""}" data-pin-option="${i}" data-pin="${esc(name)}">${o.active ? icon("check") : ""}${esc(o.label)}</button>`).join("")}`;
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
    if (t.dataset.fold) {
      if (!closed.delete(t.dataset.fold)) closed.add(t.dataset.fold);
      remember();
      render();
    } else if (t.dataset.action === "grid-show-all") {
      hiddenGrid.clear();
      for (const key of closed) if (key.startsWith("grid:") || key.startsWith("grid-port:")) closed.delete(key);
      isolatePins = false;
      remember();
      render();
    } else if (t.dataset.togglePackage) {
      showPackage = !showPackage;
      remember();
      render();
      if (showPackage) app.querySelector("#package-view .pkg-select, #package-view .pkg-pin:not(:disabled)")?.focus();
    } else if (t.dataset.action === "generate" || t.dataset.action === "changeDevice" || t.dataset.action === "packs") post({ type: t.dataset.action });
    else if (t.dataset.url) post({ type: "openUrl", url: t.dataset.url });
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
    } else if (t.dataset.freePin) post({ type: "pin", pin: t.dataset.freePin, action: { kind: "free" } });
    else if (t.dataset.reset) post({ type: "reset", id: t.dataset.reset });
    else if (t.dataset.resetAll) post({ type: "reset", scope: "all" });
    else if (t.dataset.pinOption !== undefined) {
      const p = view.package.pins.find((x) => x.name === t.dataset.pin);
      const o = p?.options?.[Number(t.dataset.pinOption)];
      closePopover();
      if (o) post({ type: "pin", pin: p.name, action: o.action });
    } else if (t.dataset.cellRow !== undefined) {
      const row = view.grid.rows[Number(t.dataset.cellRow)];
      const action = row?.cellActions?.[t.dataset.pin];
      if (action) post({ type: "pin", pin: t.dataset.pin, action });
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

  document.addEventListener("toggle", (event) => {
    const d = event.target;
    if (d.matches?.(".grid-options") && d.isConnected) gridOptions = d.open;
    if (!d.dataset?.group) return;
    if (d.open) closed.delete(d.dataset.group);
    else closed.add(d.dataset.group);
    remember();
  }, true);

  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (popover) closePopover();
    else if (showPackage) {
      showPackage = false;
      remember();
      render();
      app.querySelector(".pkg-toggle")?.focus();
    }
  });

  document.addEventListener("change", (event) => {
    const el = event.target;
    if (el.dataset.gridVisibility) {
      gridOptions = true;
      if (el.checked) hiddenGrid.delete(el.dataset.gridVisibility);
      else hiddenGrid.add(el.dataset.gridVisibility);
      remember();
      render();
      return;
    }
    if (el.dataset.action === "isolate-pins") {
      isolatePins = el.checked;
      remember();
      render();
      return;
    }
    if (el.dataset.action === "language" || el.dataset.action === "destination") {
      post({ type: el.dataset.action, value: el.value });
      return;
    }
    if (el.dataset.action === "package") {
      post({ type: "package", value: el.value });
      return;
    }
    if (el.dataset.action === "irq-priority") {
      post({ type: "interruptPriority", enabled: el.checked });
      return;
    }
    if (el.dataset.action === "irq-level") {
      post({ type: "interruptLevel", isr: el.dataset.isr, level: el.value });
      return;
    }
    if (!el.dataset.target) return;
    if (el.dataset.type === "freqSelect") {
      if (el.value === "__other") {
        customFreq.add(el.dataset.key);
        render();
        app.querySelector(`.freq-other[data-key="${el.dataset.key}"]`)?.focus();
        return;
      }
      customFreq.delete(el.dataset.key);
      post({ type: "set", target: el.dataset.target, key: el.dataset.key, value: Number(el.value) });
      return;
    }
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
