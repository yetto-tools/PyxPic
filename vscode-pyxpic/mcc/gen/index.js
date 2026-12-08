"use strict";

// Capa 3: elige el generador según el lenguaje del proyecto. Cada uno devuelve
// `{ dir, files, once, main, patch }`: `files` se regeneran siempre, `once` solo se crean si no existen (el main del usuario)
// y `patch` son funciones `(texto actual | undefined, carpeta) -> texto nuevo | undefined` (pyxpic.toml, el bloque del main).

const c = require("./c");

/** Agrega `mcc_generated_files/*.c` a `sources` de pyxpic.toml (o lo crea). Devuelve el texto nuevo o `undefined` si no cambia. */
function tomlWithSources(text, folderName, main) {
  const entry = `"${c.DIR}/*.c"`;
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
  c: (chip, state, resolved) => ({
    dir: c.DIR,
    files: c.generate(chip, state, resolved),
    once: { "main.c": c.mainTemplate(chip, resolved) },
    main: "main.c",
    patch: { "pyxpic.toml": (text, folder) => tomlWithSources(text, folder, "main.c") },
  }),
  python: (chip, state, resolved) => require("./python").generate(chip, state, resolved),
  basic: (chip, state, resolved) => require("./basic").generate(chip, state, resolved),
};

function generate(chip, state, resolved) {
  const language = LANGUAGES[state.language] ? state.language : "c";
  return LANGUAGES[language](chip, state, resolved);
}

module.exports = { generate, c, tomlWithSources, LANGUAGES: Object.keys(LANGUAGES) };
