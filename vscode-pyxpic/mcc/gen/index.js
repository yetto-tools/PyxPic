"use strict";

// Capa 3: elige el generador según el lenguaje del proyecto. Cada uno devuelve
// `{ dir, files, once, main, toml }`: `files` se regeneran siempre, `once` solo se crean si no existen (el main del usuario),
// `toml` dice si hay que agregar `dir/*.c` a pyxpic.toml.

const c = require("./c");

const LANGUAGES = {
  c: (chip, state, resolved) => ({ dir: c.DIR, files: c.generate(chip, state, resolved), once: { "main.c": c.mainTemplate(chip, resolved) }, main: "main.c", toml: true }),
  python: (chip, state, resolved) => require("./python").generate(chip, state, resolved),
  basic: (chip, state, resolved) => require("./basic").generate(chip, state, resolved),
};

function generate(chip, state, resolved) {
  const language = LANGUAGES[state.language] ? state.language : "c";
  return LANGUAGES[language](chip, state, resolved);
}

module.exports = { generate, c, LANGUAGES: Object.keys(LANGUAGES) };
