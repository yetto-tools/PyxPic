"use strict";

// Grabador K150: PyxPic no habla con la placa. Cada acción se la pide a la extensión PicBrnCraft (que trae el programa) con el PIC y el .hex
// de este programa, para que no haya que ajustar `k150.chip` a mano. Sin dependencia de VS Code para poder probarlo con `node --test`.

const fs = require("node:fs");
const path = require("node:path");
const xc8 = require("./xc8");

const EXTENSION_ID = "local.picbrncraft";
const MIN_VERSION = [0, 4, 0];
const DOWNLOAD_URL = "https://github.com/yetto-tools/PicBrnCraft/releases/latest";

/** Las acciones de la sección "Grabador K150", en el orden en que se muestran. */
const actions = Object.freeze([
  { label: "Compilar y grabar", command: "pyxpic.buildAndFlash", icon: "zap" },
  { label: "Grabar el último HEX", command: "pyxpic.flash", icon: "arrow-up" },
  { label: "Verificar el chip", command: "pyxpic.k150Verify", icon: "verified" },
  { label: "Leer el chip a un HEX…", command: "pyxpic.k150Read", icon: "arrow-down" },
  { label: "Borrar el chip", command: "pyxpic.k150Erase", icon: "trash" },
  { label: "¿Está en blanco?", command: "pyxpic.k150Blank", icon: "circle-outline" },
  { label: "Leer ID del chip", command: "pyxpic.k150Info", icon: "info" },
  { label: "Ver fusibles", command: "pyxpic.k150Fuses", icon: "symbol-boolean" },
  { label: "Elegir puerto o simulador", command: "pyxpic.k150Port", icon: "plug" },
  { label: "Elegir chip del grabador…", command: "pyxpic.k150Chip", icon: "chip" },
  { label: "Prueba de voltajes (sin chip)", command: "pyxpic.k150Voltage", icon: "pulse" },
  { label: "Abrir PicBrnCraft", command: "pyxpic.k150Open", icon: "link-external" },
]);

/** `PIC16F887` -> `16F887`, que es como lo nombra el grabador. */
/** El chip que el usuario fijó a mano para este espacio de trabajo (si no, el grabador sigue al PIC del proyecto). */
const CHIP_OVERRIDE_KEY = "pyxpic.k150.chipOverride";

function chipName(device) {
  return device ? String(device).replace(/^PIC/i, "").toUpperCase() : undefined;
}

/**
 * El texto del botón de la barra de estado: `COM (COM8/16F887)`, el puerto de PicBrnCraft (`k150.port`; vacío = lo detecta la aplicación, «auto»;
 * con `k150.simulate`, «SIM») y el PIC con el que se compila y graba.
 */
function portLabel(port, chip, simulate) {
  const name = typeof port === "string" ? port.trim() : "";
  const where = simulate ? "SIM" : name || "auto";
  const pic = chipName(chip);
  return pic ? `${where}/${pic}` : where;
}

function portText(port, chip, simulate) {
  return `$(plug) COM (${portLabel(port, chip, simulate)})`;
}

function supported(version) {
  const parts = String(version).split(".").map(Number);
  for (let i = 0; i < MIN_VERSION.length; i += 1) {
    if ((parts[i] || 0) !== MIN_VERSION[i]) return (parts[i] || 0) > MIN_VERSION[i];
  }
  return true;
}

/**
 * Registra los comandos. `program()` describe el programa activo (o `undefined`):
 * `{ uri, device, hex, build() }`, donde `hex` es el último compilado y `build()` compila y devuelve la ruta del .hex.
 */
function register(vscode, context, { program, onPort = () => {} }) {
  async function ready() {
    const extension = vscode.extensions.getExtension(EXTENSION_ID);
    if (extension && supported(extension.packageJSON.version)) return true;
    const reason = extension ? `la versión ${extension.packageJSON.version} es antigua; hace falta la ${MIN_VERSION.join(".")} o posterior` : "no está instalada";
    const choice = await vscode.window.showErrorMessage(`PyxPic: para usar el K150 se necesita la extensión PicBrnCraft, y ${reason}.`, "Descargar");
    if (choice === "Descargar") await vscode.env.openExternal(vscode.Uri.parse(DOWNLOAD_URL));
    return false;
  }

  const run = (command, ...args) => vscode.commands.executeCommand(command, ...args);

  /** El programa activo, o un aviso si no hay uno abierto. */
  async function needProgram() {
    const current = await program();
    if (!current) void vscode.window.showErrorMessage("PyxPic: abre el programa (Python o BASIC) que quieres grabar.");
    return current;
  }

  /** El PIC del programa activo: las operaciones sobre el chip no se hacen con uno adivinado. */
  async function needChip() {
    const current = await needProgram();
    if (!current) return undefined;
    const chip = chipName(current.device);
    if (!chip) {
      void vscode.window.showErrorMessage("PyxPic: este programa no declara el PIC, así que no se sabe qué chip tratar.");
      return undefined;
    }
    return { ...current, chip };
  }

  const hexOf = (current) => (current.hex && fs.existsSync(current.hex) ? current.hex : undefined);

  async function flash(current, hex) {
    // C y ensamblador: PicBrnCraft solo busca el .hex de programas PyxPic, así que se confirma aquí y se le pide grabarlo.
    if (xc8.kindOf(current.uri.fsPath)) {
      const chip = chipName(current.device);
      if (!hex || !chip) {
        void vscode.window.showErrorMessage("PyxPic: compila el archivo antes de grabarlo.");
        return;
      }
      const answer = await vscode.window.showWarningMessage(`¿Grabar ${path.basename(hex)} en un PIC${chip}?`, { modal: true, detail: hex }, "Grabar");
      if (answer === "Grabar") await run("k150.program", vscode.Uri.file(hex), { chip });
      return;
    }
    // Sin .hex recordado, PicBrnCraft busca el del programa (mismo nombre o la salida del proyecto).
    await run("k150.programPyxPic", current.uri, { hex, chip: chipName(current.device) });
  }

  const handlers = {
    "pyxpic.buildAndFlash": async () => {
      const current = await needProgram();
      if (!current) return;
      const hex = await current.build();
      // compilar puede haber preguntado el PIC (C sin declararlo): se vuelve a leer
      if (hex) await flash({ ...current, device: current.device || (await program())?.device }, hex);
    },
    "pyxpic.flash": async () => {
      const current = await needProgram();
      if (current) await flash(current, hexOf(current));
    },
    "pyxpic.k150Verify": async () => {
      const current = await needChip();
      if (!current) return;
      const hex = hexOf(current);
      if (!hex) {
        void vscode.window.showErrorMessage("PyxPic: compila el programa antes de verificar el chip contra él.");
        return;
      }
      await run("k150.verify", vscode.Uri.file(hex), { chip: current.chip });
    },
    "pyxpic.k150Port": async () => {
      await run("k150.selectPort");
      onPort();
    },
    "pyxpic.k150Chip": async () => {
      const override = context.workspaceState.get(CHIP_OVERRIDE_KEY);
      const current = await program();
      const auto = chipName(current?.autoDevice);
      const items = [
        { label: "$(sync) Automático: seguir el PIC del proyecto", description: `${auto ? `ahora ${auto}` : "sin PIC declarado"}${override ? "" : " · actual"}`, auto: true },
        { label: "$(list-selection) Elegir otro chip…", description: override ? `actual: ${override}` : "fijarlo a mano", manual: true },
      ];
      const picked = await vscode.window.showQuickPick(items, { title: "PyxPic: chip del grabador K150", placeHolder: "El chip con el que se graba y verifica" });
      if (!picked) return;
      if (picked.auto) await context.workspaceState.update(CHIP_OVERRIDE_KEY, undefined);
      else {
        await run("k150.selectChip");
        const chip = chipName(vscode.workspace.getConfiguration("k150").get("chip"));
        if (!chip) return;
        await context.workspaceState.update(CHIP_OVERRIDE_KEY, chip);
      }
      onPort();
    },
    "pyxpic.k150Open": () => run("k150.openApp"),
  };
  for (const [name, command] of [["Read", "k150.read"], ["Erase", "k150.erase"], ["Blank", "k150.blank"], ["Info", "k150.info"], ["Fuses", "k150.showFuses"], ["Voltage", "k150.voltageTest"]]) {
    handlers[`pyxpic.k150${name}`] = async () => {
      const current = await needChip();
      if (current) await run(command, undefined, { chip: current.chip });
    };
  }

  for (const [command, handler] of Object.entries(handlers)) {
    context.subscriptions.push(vscode.commands.registerCommand(command, async () => {
      if (await ready()) await handler();
    }));
  }
}

module.exports = { actions, register, chipName, CHIP_OVERRIDE_KEY, portText, portLabel, supported, EXTENSION_ID };
