"use strict";

// Pruebas dentro de un VS Code real (Extension Development Host), con un perfil y una carpeta temporales:
//   cargo build -p pyxpic-cli && npm run test:vscode
// Usa el VS Code instalado (o VSCODE_EXE). No toca su configuración ni sus extensiones.

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const extension = path.resolve(__dirname, "../..");
const root = path.resolve(extension, "..");
const binary = path.join(root, "target", "debug", process.platform === "win32" ? "pyxpic.exe" : "pyxpic");

function codeExecutable() {
  const candidates = [
    process.env.VSCODE_EXE,
    process.env.LOCALAPPDATA && path.join(process.env.LOCALAPPDATA, "Programs", "Microsoft VS Code", "Code.exe"),
    process.env.ProgramFiles && path.join(process.env.ProgramFiles, "Microsoft VS Code", "Code.exe"),
    "/usr/share/code/code",
    "/Applications/Visual Studio Code.app/Contents/MacOS/Electron",
  ];
  return candidates.find((candidate) => candidate && fs.existsSync(candidate));
}

const code = codeExecutable();
if (!code) throw new Error("no se encontró VS Code: indica VSCODE_EXE");
if (!fs.existsSync(binary)) throw new Error("ejecuta antes: cargo build -p pyxpic-cli");

// los nombres llevan espacios a propósito: las rutas reales los tienen
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pyxpic en vscode "));
const workspace = path.join(temp, "mi carpeta");
const userData = path.join(temp, "perfil");
const results = path.join(temp, "resultados.txt");
fs.mkdirSync(workspace, { recursive: true });
fs.mkdirSync(path.join(userData, "User"), { recursive: true });
fs.writeFileSync(
  path.join(userData, "User", "settings.json"),
  JSON.stringify({ "pyxpic.executable": binary, "pyxpic.devicesDir": path.join(root, "devices"), "security.workspace.trust.enabled": false, "telemetry.telemetryLevel": "off" }),
);

// lo heredado del terminal de VS Code haría que Code.exe se comportara como Node
const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^(ELECTRON_|VSCODE_)/.test(name)));
const run = spawnSync(
  code,
  [
    workspace,
    `--extensionDevelopmentPath=${extension}`,
    `--extensionTestsPath=${path.join(__dirname, "suite.js")}`,
    `--user-data-dir=${userData}`,
    `--extensions-dir=${path.join(temp, "extensiones")}`,
    "--disable-workspace-trust",
    "--skip-welcome",
    "--skip-release-notes",
    "--disable-gpu",
  ],
  { env: { ...env, PYXPIC_TEST_RESULTS: results, PYXPIC_ROOT: root }, stdio: "ignore", timeout: 240000 },
);

// segunda ejecucion: espacio de trabajo SIN confianza. La extension en desarrollo (--extensionDevelopmentPath) se activa aunque no haya
// confianza, asi que se prueba la extension INSTALADA desde su .vsix en una carpeta de extensiones aislada.
const untrustedUser = path.join(temp, "perfil sin confianza");
const untrustedExtensions = path.join(temp, "extensiones sin confianza");
const stub = path.join(temp, "solo pruebas");
fs.mkdirSync(path.join(untrustedUser, "User"), { recursive: true });
fs.mkdirSync(stub, { recursive: true });
fs.writeFileSync(path.join(stub, "package.json"), JSON.stringify({ name: "solo-pruebas", publisher: "pyxpic", version: "0.0.0", engines: { vscode: "^1.90.0" } }));
fs.writeFileSync(path.join(untrustedUser, "User", "settings.json"), JSON.stringify({ "security.workspace.trust.enabled": true, "security.workspace.trust.startupPrompt": "never", "telemetry.telemetryLevel": "off" }));
const vsix = spawnSync(`npx --yes @vscode/vsce package --allow-missing-repository -o "${path.join(temp, "ext.vsix")}"`, { cwd: extension, env, stdio: "ignore", shell: true });
const cli = process.platform === "win32" ? path.join(path.dirname(code), "bin", "code.cmd") : path.join(path.dirname(code), "bin", "code");
const install = vsix.status === 0 ? spawnSync(`"${cli}" --install-extension "${path.join(temp, "ext.vsix")}" --extensions-dir="${untrustedExtensions}" --user-data-dir="${untrustedUser}"`, { env, stdio: "ignore", shell: true }) : vsix;
const trustRun = (expect, trustEnabled) => {
  fs.writeFileSync(path.join(untrustedUser, "User", "settings.json"), JSON.stringify({ "security.workspace.trust.enabled": trustEnabled, "security.workspace.trust.startupPrompt": "never", "telemetry.telemetryLevel": "off" }));
  return spawnSync(code, [workspace, `--extensionDevelopmentPath=${stub}`, `--extensionTestsPath=${path.join(__dirname, "untrusted.js")}`, `--user-data-dir=${untrustedUser}`, `--extensions-dir=${untrustedExtensions}`, "--skip-welcome", "--skip-release-notes", "--disable-gpu"], { env: { ...env, PYXPIC_TEST_RESULTS: results, PYXPIC_EXPECT: expect }, stdio: "ignore", timeout: 120000 });
};
const untrusted = install.status === 0 ? trustRun("absent", true) : install;
const control = install.status === 0 ? trustRun("present", false) : install;

console.log(fs.existsSync(results) ? fs.readFileSync(results, "utf8") : "VS Code no llegó a ejecutar las pruebas");
if (run.status !== 0) console.log(`VS Code terminó con código ${run.status}${run.error ? `: ${run.error.message}` : ""}`);
if (untrusted.status !== 0) console.log(`(vsix=${vsix.status} instalar=${install.status}) la prueba del espacio sin confianza terminó con código ${untrusted.status}${untrusted.error ? `: ${untrusted.error.message}` : ""}`);
process.exit(run.status === 0 && untrusted.status === 0 && control.status === 0 ? 0 : 1);
