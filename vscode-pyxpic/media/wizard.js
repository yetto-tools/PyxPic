// Asistente "Nuevo proyecto" tipo MPLAB X: pasos Tipo → Dispositivo → Lenguaje y compilador → Reloj → Carpeta → Resumen.
(function () {
  "use strict";
  const vscode = acquireVsCodeApi();
  const root = document.getElementById("wizard");
  const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  const post = (m) => vscode.postMessage(m);
  const COMPILERS = { pyxpic: "PyxPic (sin MPLAB X ni XC8)", xc8: "XC8 / PIC-AS de Microchip" };
  const KINDS = [
    { id: "new", title: "Proyecto nuevo", text: "Elige el PIC, el lenguaje y el reloj. Con C, Python o BASIC se crea listo para el Code Configurator." },
    { id: "mplab", title: "Importar proyecto de MPLAB X", text: "Lee nbproject/configurations.xml (PIC, compilador y fuentes) y agrega pyxpic.toml en la misma carpeta." },
    { id: "hex", title: "Desde un .hex ya compilado", text: "Como «Prebuilt» de MPLAB: guarda el .hex con su PIC para verificarlo o grabarlo sin fuentes." },
  ];
  const s = { step: 0, kind: "new", filter: "", family: "", name: "proyecto_pic", openConfigurator: true, compiler: "pyxpic", language: "c" };

  const steps = () => (s.kind === "new" ? ["Tipo", "Dispositivo", "Lenguaje", "Reloj", "Carpeta", "Resumen"] : s.kind === "mplab" ? ["Tipo", "Proyecto MPLAB X", "Resumen"] : ["Tipo", "Dispositivo", "Archivo .hex", "Carpeta", "Resumen"]);
  const stepName = () => steps()[s.step];
  const fmt = (h) => (h >= 1e6 ? `${+(h / 1e6).toPrecision(7)} MHz` : h >= 1e3 ? `${+(h / 1e3).toPrecision(7)} kHz` : `${h} Hz`);
  const target = () => `${s.parent}${s.parent?.includes("\\") ? "\\" : "/"}${s.name}`;

  function canNext() {
    switch (stepName()) {
      case "Dispositivo": return !!s.device && !!s.summary;
      case "Lenguaje": return !!s.language;
      case "Reloj": return !!s.clock?.source && Number(s.clock.hz) > 0;
      case "Carpeta": return !!s.name && !!s.parent;
      case "Proyecto MPLAB X": return !!s.mplab?.info?.device;
      case "Archivo .hex": return !!s.hexPath;
      default: return true;
    }
  }

  function kindStep() {
    return `<div class="cards">${KINDS.map((k) => `<button class="card${s.kind === k.id ? " selected" : ""}" data-kind="${k.id}" aria-pressed="${s.kind === k.id}"><strong>${esc(k.title)}</strong><span>${esc(k.text)}</span></button>`).join("")}</div>`;
  }

  function deviceStep() {
    const families = [...new Set(s.devices.map((d) => d.family))];
    const q = s.filter.trim().toUpperCase().replace(/^PIC/, "");
    const matches = s.devices.filter((d) => (!s.family || d.family === s.family) && (!q || d.name.includes(q)));
    // los de arquitecturas sin generadores (gama base, PIC16F1xxx, PIC18) se ocultan salvo que se pidan
    const hidden = matches.filter((d) => !d.supported).length;
    const list = s.showUnsupported ? matches : matches.filter((d) => d.supported);
    const sum = s.summary;
    return `<div class="device-step">
      <div class="device-pick">
        <div class="filters"><input data-field="filter" value="${esc(s.filter)}" placeholder="Buscar: 16F876A, 12F675…" aria-label="Buscar PIC" spellcheck="false">
        <select data-field="family" aria-label="Familia"><option value="">Todas las familias (${s.devices.length})</option>${families.map((f) => `<option${s.family === f ? " selected" : ""}>${esc(f)}</option>`).join("")}</select></div>
        <p class="hint packs-line">${hidden ? `<button class="link" data-action="toggleUnsupported">${s.showUnsupported ? "Ocultar" : "Mostrar"} ${hidden} no soportados</button> · ` : ""}PIC de ${s.packs?.length ? s.packs.map((p) => esc(p.name)).join(", ") : "ningún .atpack"} · <button class="link" data-action="packs" title="${esc((s.packs || []).map((p) => p.path).join(" · ") || (s.folders || []).join(" · "))}">Descargar o elegir .atpack…</button></p>
        <ul class="device-list" role="listbox" aria-label="PIC">${list.map((d) => `<li role="option" aria-selected="${s.device === d.name}">${d.supported ? `<button data-device="${esc(d.name)}" class="${s.device === d.name ? "selected" : ""}"><span>${esc(d.name)}</span><small class="${d.pyxpic ? "ok" : "xc8"}">${d.pyxpic ? "PyxPic + XC8" : "XC8"}</small></button>` : `<button disabled title="${esc(d.reason || "aún no soportado")}"><span>${esc(d.name)}</span><small class="no">no soportado</small></button>`}</li>`).join("") || '<li class="empty">Ningún PIC coincide.</li>'}</ul>
      </div>
      <aside class="device-info">${sum ? `<h2>${esc(s.device)}</h2><dl class="info">
        <div><dt>Núcleo</dt><dd>${esc(sum.arch)}</dd></div><div><dt>Programa</dt><dd>${sum.memory.program_words} palabras</dd></div>
        <div><dt>RAM</dt><dd>${sum.memory.ram_bytes} B</dd></div><div><dt>EEPROM</dt><dd>${sum.memory.eeprom_bytes} B</dd></div>
        <div><dt>Encapsulado</dt><dd>${esc(sum.package)}</dd></div><div><dt>GPIO</dt><dd>${esc(sum.gpio)}</dd></div></dl>
        <p class="hint">Periféricos: ${esc(sum.resources.join(", ") || "solo GPIO")}</p>
        <p class="hint">${s.pyxpic ? "PyxPic lo compila en C, ensamblador, Python y BASIC; también XC8." : "PyxPic todavía no tiene Device Pack de este PIC: C y ensamblador con XC8 (el Code Configurator funciona igual)."}</p>` : '<p class="empty">Elige un PIC para ver sus datos.</p>'}</aside></div>`;
  }

  function languageStep() {
    const arch = s.summary?.arch;
    const langs = s.languages.map((l) => ({ ...l, disabled: (l.pyxpicOnly && !s.pyxpic) || (l.archs && arch && !l.archs.includes(arch)) }));
    const lang = langs.find((l) => l.id === s.language);
    const compilers = (lang?.compilers || []).filter((c) => c !== "pyxpic" || s.pyxpic);
    if (!compilers.includes(s.compiler)) s.compiler = compilers[0];
    return `<fieldset><legend>Lenguaje</legend>${langs.map((l) => `<label class="radio${l.disabled ? " disabled" : ""}"><input type="radio" name="language" value="${l.id}"${s.language === l.id ? " checked" : ""}${l.disabled ? " disabled" : ""}> ${esc(l.label)}${l.disabled ? (l.archs && arch && !l.archs.includes(arch) ? " — aún no disponible para PIC18" : " — solo PIC con Device Pack de PyxPic") : ""}</label>`).join("")}</fieldset>
      <fieldset><legend>Compilador</legend>${compilers.map((c) => `<label class="radio"><input type="radio" name="compiler" value="${c}"${s.compiler === c ? " checked" : ""}> ${esc(COMPILERS[c])}</label>`).join("")}</fieldset>
      ${lang?.configurator ? `<label class="field check"><input type="checkbox" data-field="openConfigurator"${s.openConfigurator ? " checked" : ""}><span>Abrir el Code Configurator al terminar</span></label>` : ""}`;
  }

  function clockStep() {
    const choice = s.clocks.find((c) => c.value === s.clock?.source);
    return `<div class="form"><div class="field"><label for="clk">Fuente de reloj</label><select id="clk" data-field="source">${s.clocks.map((c) => `<option value="${esc(c.value)}"${c.value === s.clock?.source ? " selected" : ""}>${esc(c.label)}</option>`).join("")}</select>${choice?.detail ? `<small>${esc(choice.detail)}</small>` : ""}</div>
      <div class="field"><label for="hz">Frecuencia</label>${choice?.hz
        ? `<select id="hz" data-field="hz">${choice.hz.map((h) => `<option value="${h}"${Number(s.clock.hz) === h ? " selected" : ""}>${fmt(h)}</option>`).join("")}</select>`
        : choice?.options?.length
          ? `<div class="freq"><select id="hz" data-field="hzList">${choice.options.map((h) => `<option value="${h}"${!s.otherHz && Number(s.clock.hz) === h ? " selected" : ""}>${fmt(h)}</option>`).join("")}<option value="__other"${s.otherHz || !choice.options.includes(Number(s.clock.hz)) ? " selected" : ""}>Otra frecuencia…</option></select>${s.otherHz || !choice.options.includes(Number(s.clock.hz)) ? `<input class="freq-other" data-field="hz" type="number" min="${choice.range.min}" max="${choice.range.max}" value="${esc(s.clock?.hz)}" aria-label="Otra frecuencia en Hz">` : ""}</div>`
          : `<input id="hz" data-field="hz" type="number" min="1" value="${esc(s.clock?.hz)}">`}
        ${choice?.range ? `<small>Rango seguro: ${fmt(choice.range.min)} a ${fmt(choice.range.max)} · ${choice.range.confirmed ? esc(choice.range.source) : `sin confirmar · ${esc(choice.range.source)}`}</small>` : choice && !choice.hz ? "<small>Sin límites del datasheet para este PIC (su Device Pack no los tiene).</small>" : ""}</div></div>
      <p class="hint">Los fusibles, el resto del reloj y los periféricos se ajustan después en el Code Configurator.</p>`;
  }

  function folderStep() {
    return `<div class="form"><div class="field"><label for="name">Nombre del proyecto</label><input id="name" data-field="name" value="${esc(s.name)}" spellcheck="false"></div>
      <div class="field"><label>Ubicación</label><div class="row"><code>${esc(s.parent)}</code><button class="secondary" data-action="browse">Cambiar…</button></div></div>
      <p class="hint">Se crea <code>${esc(target())}</code></p></div>`;
  }

  function mplabStep() {
    const m = s.mplab;
    return `<p><button class="secondary" data-action="browseMplab">Elegir carpeta del proyecto MPLAB X…</button></p>
      ${m?.error ? `<ul class="messages"><li class="error"><span>✖</span>${esc(m.error)}</li></ul>` : ""}
      ${m?.info ? `<dl class="info"><div><dt>Carpeta</dt><dd>${esc(m.folder)}</dd></div><div><dt>PIC</dt><dd>${esc(m.info.device)}${m.known ? "" : " (sin DFP instalado)"}</dd></div>
        <div><dt>Compilador en MPLAB</dt><dd>${esc(m.info.toolchain || "?")} ${esc(m.info.toolchainVersion || "")}</dd></div><div><dt>Fuentes</dt><dd>${esc(m.info.sources.join(", ") || "ninguno")}</dd></div></dl>
        ${m.info.mcc ? '<p class="hint">Trae código de MCC (mcc_generated_files): se compila tal cual. Para reconfigurarlo con PyxPic abre el Code Configurator en esa carpeta.</p>' : ""}
        <fieldset><legend>Compilar con</legend>${["pyxpic", "xc8"].map((c) => `<label class="radio"><input type="radio" name="compiler" value="${c}"${s.compiler === c ? " checked" : ""}> ${esc(COMPILERS[c])}</label>`).join("")}</fieldset>` : ""}`;
  }

  function hexStep() {
    return `<p><button class="secondary" data-action="browseHex">Elegir archivo .hex…</button></p>${s.hexPath ? `<p><code>${esc(s.hexPath)}</code></p>` : ""}<p class="hint">El .hex se copia a la carpeta del proyecto. Sirve para verificarlo, leerlo o grabarlo con el K150 sin tener los fuentes.</p>`;
  }

  function summaryStep() {
    const rows = s.kind === "mplab"
      ? [["Tipo", "Importar MPLAB X"], ["Carpeta", s.mplab.folder], ["PIC", s.mplab.info.device], ["Compilador", COMPILERS[s.compiler]]]
      : s.kind === "hex"
        ? [["Tipo", "Desde .hex"], ["PIC", s.device], [".hex", s.hexPath], ["Carpeta", target()]]
        : [["Tipo", "Proyecto nuevo"], ["PIC", s.device], ["Lenguaje", s.languages.find((l) => l.id === s.language).label], ["Compilador", COMPILERS[s.compiler]], ["Reloj", `${s.clock.source} · ${Number(s.clock.hz).toLocaleString("es")} Hz`], ["Carpeta", target()]];
    return `<dl class="summary">${rows.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${esc(v)}</dd></div>`).join("")}</dl>`;
  }

  function render() {
    if (!s.devices) return;
    const name = stepName();
    const body = { Tipo: kindStep, Dispositivo: deviceStep, Lenguaje: languageStep, Reloj: clockStep, Carpeta: folderStep, "Proyecto MPLAB X": mplabStep, "Archivo .hex": hexStep, Resumen: summaryStep }[name]();
    const last = s.step === steps().length - 1;
    const keep = document.activeElement?.dataset?.field;
    root.innerHTML = `<header class="wizard-head"><p class="brand"><strong>PyxPic</strong> · Nuevo proyecto</p>
      <ol class="stepper">${steps().map((st, i) => `<li class="${i === s.step ? "current" : i < s.step ? "done" : ""}"${i === s.step ? ' aria-current="step"' : ""}>${esc(st)}</li>`).join("")}</ol></header>
      <section class="wizard-main"><h1>${esc(name)}</h1>${s.error ? `<ul class="messages"><li class="error"><span>✖</span>${esc(s.error)}</li></ul>` : ""}${body}</section>
      <footer class="wizard-foot"><button class="secondary" data-action="back"${s.step ? "" : " disabled"}>Atrás</button><button class="primary" data-action="${last ? "create" : "next"}"${canNext() ? "" : " disabled"}>${last ? "Crear proyecto" : "Siguiente"}</button></footer>`;
    if (keep) {
      const el = root.querySelector(`[data-field="${keep}"]`);
      if (el) {
        el.focus();
        if (el.setSelectionRange && typeof el.value === "string") el.setSelectionRange(el.value.length, el.value.length);
      }
    }
  }

  root.addEventListener("click", (e) => {
    const t = e.target.closest("button");
    if (!t) return;
    if (t.dataset.kind) {
      s.kind = t.dataset.kind;
      if (s.kind === "mplab") s.compiler = "pyxpic";
    } else if (t.dataset.device) {
      s.device = t.dataset.device;
      s.summary = undefined;
      post({ type: "device", device: s.device });
    } else if (t.dataset.action === "next") s.step++;
    else if (t.dataset.action === "back") s.step--;
    else if (t.dataset.action === "browse") post({ type: "browse", current: s.parent });
    else if (t.dataset.action === "browseMplab") post({ type: "browseMplab" });
    else if (t.dataset.action === "browseHex") post({ type: "browseHex" });
    else if (t.dataset.action === "toggleUnsupported") s.showUnsupported = !s.showUnsupported;
    else if (t.dataset.action === "packs") {
      post({ type: "packs" });
      return;
    }
    else if (t.dataset.action === "create") {
      s.error = undefined;
      post({ type: "create", kind: s.kind, device: s.device, language: s.language, compiler: s.compiler, clock: s.clock && { source: s.clock.source, hz: Number(s.clock.hz) }, name: s.name, parent: s.parent, openConfigurator: s.openConfigurator, mplabFolder: s.mplab?.folder, info: s.mplab?.info, hexPath: s.hexPath });
      return;
    }
    render();
  });

  root.addEventListener("input", (e) => {
    const f = e.target.dataset.field;
    if (f === "filter" || f === "name") {
      s[f] = e.target.value;
      render();
    }
  });

  root.addEventListener("change", (e) => {
    const t = e.target;
    if (t.name === "language") s.language = t.value;
    else if (t.name === "compiler") s.compiler = t.value;
    else if (t.dataset.field === "family") s.family = t.value;
    else if (t.dataset.field === "openConfigurator") s.openConfigurator = t.checked;
    else if (t.dataset.field === "source") {
      const c = s.clocks.find((x) => x.value === t.value);
      // al cambiar de modo, la frecuencia queda en una válida para ese modo (la más alta de la lista)
      s.otherHz = false;
      s.clock = { source: t.value, hz: c?.hz ? Math.max(...c.hz) : c?.options?.length ? (c.options.includes(Number(s.clock?.hz)) ? Number(s.clock.hz) : Math.max(...c.options)) : s.clock?.hz || 4000000 };
    } else if (t.dataset.field === "hzList") {
      s.otherHz = t.value === "__other";
      if (!s.otherHz) s.clock = { ...s.clock, hz: Number(t.value) };
    } else if (t.dataset.field === "hz") s.clock = { ...s.clock, hz: Number(t.value) };
    else return;
    render();
  });

  window.addEventListener("message", (e) => {
    const m = e.data;
    if (m.type === "init") Object.assign(s, { devices: m.devices, parent: s.parent || m.parent, languages: m.languages, packs: m.packs, folders: m.folders });
    else if (m.type === "device" && m.device === s.device) {
      s.summary = m.summary;
      s.clocks = m.clocks;
      s.pyxpic = m.pyxpic;
      const internal = m.clocks.find((c) => c.kind === "internal" && (!/CLK/.test(c.value) || /NOCLK/.test(c.value))) || m.clocks.find((c) => c.value === "XT") || m.clocks.find((c) => c.kind === "crystal") || m.clocks[0];
      s.clock = internal ? { source: internal.value, hz: internal.hz ? Math.max(...internal.hz) : 4000000 } : undefined;
      if (!m.pyxpic && (s.language === "python" || s.language === "basic")) s.language = "c";
      // PIC18: por ahora solo C para XC8
      if (m.summary?.arch === "pic18") {
        s.language = "c";
        s.compiler = "xc8";
      }
    } else if (m.type === "folder") s.parent = m.path;
    else if (m.type === "mplab") s.mplab = m;
    else if (m.type === "hex") s.hexPath = m.path;
    else if (m.type === "error") s.error = m.message;
    render();
  });

  post({ type: "ready" });
})();
