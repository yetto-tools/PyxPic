"use strict";

// Capa 3: elige el generador según el lenguaje del proyecto. Cada uno devuelve
// `{ dir, files, once, main, patch }`: `files` se regeneran siempre, `once` solo se crean si no existen (el main del usuario)
// y `patch` son funciones `(texto actual | undefined, carpeta) -> texto nuevo | undefined` (pyxpic.toml, el bloque del main).

const c = require("./c");

/** Agrega los controladores a `sources` de pyxpic.toml. */
function tomlWithSources(text, folderName, main, dir = c.DIR) {
  const entry = `"${dir}/*.c"`;
  if (text === undefined) return `[project]\nname = "${folderName}"\nmain = "${main}"\nsources = [${entry}]\n`;
  if (text.includes(entry)) return undefined;
  const sources = /^(\s*sources\s*=\s*\[)([^\]]*)\]/m.exec(text);
  if (sources) {
    const inner = sources[2].trim();
    return text.replace(sources[0], `${sources[1]}${inner ? `${inner.replace(/,\s*$/, "")}, ` : ""}${entry}]`);
  }
  const mainLine = /^\s*main\s*=.*$/m.exec(text);
  if (mainLine) return text.replace(mainLine[0], `${mainLine[0]}\nsources = [${entry}]`);
  const project = /^\[project\]\s*$/m.exec(text);
  if (project) return text.replace(project[0], `${project[0]}\nsources = [${entry}]`);
  return `[project]\nsources = [${entry}]\n\n${text}`;
}

const LANGUAGES = {
  c: (chip, state, resolved, { main = "main.c", legacy = false, classicDrivers = false } = {}) => {
    const layout = legacy ? c.LEGACY_LAYOUT : classicDrivers ? c.CLASSIC_DRIVER_LAYOUT : c.DRIVER_LAYOUT;
    const include = c.includePath(main, layout);
    return {
      dir: layout.dir,
      files: c.generate(chip, state, resolved, layout),
      once: { [main]: c.mainTemplate(chip, resolved, include) },
      main,
      include,
      patch: { "pyxpic.toml": (text, folder) => tomlWithSources(text, folder, main, layout.dir) },
    };
  },
  python: (chip, state, resolved, options) => require("./python").generate(chip, state, resolved, options),
  basic: (chip, state, resolved, options) => require("./basic").generate(chip, state, resolved, options),
  asm: (chip, state, resolved, options) => require("./asm").generate(chip, state, resolved, options),
};

/** `options.main` es el programa principal del proyecto (el `main` de pyxpic.toml); sin él, main.c/main.py/main.bas/main.s. */
function generate(chip, state, resolved, options = {}) {
  const language = LANGUAGES[state.language] ? state.language : "c";
  return LANGUAGES[language](chip, state, resolved, options);
}

module.exports = { generate, c, tomlWithSources, LANGUAGES: Object.keys(LANGUAGES) };
