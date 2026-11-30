"use strict";

// La extension INSTALADA (no la que se desarrolla: esa se activa siempre) frente a la confianza del espacio de trabajo.
// run.js lo lanza dos veces: PYXPIC_EXPECT=absent (espacio sin confianza: VS Code no carga la extension, porque su manifiesto
// dice untrustedWorkspaces.supported = false) y PYXPIC_EXPECT=present (control, confianza desactivada: sin el control, "ausente"
// tambien significaria "no se instalo").

const fs = require("node:fs");
const vscode = require("vscode");

exports.run = async function run() {
  const report = (line) => fs.appendFileSync(process.env.PYXPIC_TEST_RESULTS, `${line}\n`);
  const expect = process.env.PYXPIC_EXPECT;
  await new Promise((resolve) => setTimeout(resolve, 5000));
  const extension = vscode.extensions.getExtension("pyxpic.pyxpic-ide");
  if (extension) await Promise.resolve(vscode.commands.executeCommand("pyxpic.welcome")).catch(() => undefined);
  const trusted = vscode.workspace.isTrusted;
  const ok = expect === "absent" ? !extension && trusted === false : Boolean(extension) && trusted === true;
  report(`${ok ? "ok  " : "FALLA"} extensión instalada, espacio ${expect === "absent" ? "sin" : "con"} confianza: isTrusted=${trusted}, cargada=${Boolean(extension)}`);
  if (!ok) throw new Error(`se esperaba la extensión ${expect}`);
};
