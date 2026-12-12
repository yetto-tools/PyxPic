"use strict";

const fs = require("node:fs");
const path = require("node:path");

function projectTools(file, workspace, configured, devicesDir) {
  const root = path.resolve(workspace);
  const candidate = path.resolve(file);
  // Inicio de PyxPic puede llamar esta función sin un editor activo y pasar la
  // carpeta del proyecto. No debemos subir al padre en ese caso: allí no están
  // Cargo.toml ni los Device Packs.
  let dir = fs.existsSync(candidate) && fs.statSync(candidate).isDirectory()
    ? candidate
    : path.dirname(candidate);
  while (dir === root || (!path.relative(root, dir).startsWith("..") && !path.isAbsolute(path.relative(root, dir)))) {
    const devices = path.join(dir, "devices");
    if (fs.existsSync(path.join(dir, "Cargo.toml")) && fs.existsSync(devices)) {
      const name = process.platform === "win32" ? "pyxpic.exe" : "pyxpic";
      const debug = path.join(dir, "target", "debug", name);
      const release = path.join(dir, "target", "release", name);
      const executable = configured === "pyxpic" ? [debug, release].find((candidate) => fs.existsSync(candidate)) || configured : configured;
      return { executable, devices: devicesDir || devices };
    }
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return { executable: configured, devices: devicesDir };
}

const info = {
  uint8: "Entero sin signo de 8 bits: 0 a 255; ocupa 1 byte de RAM cuando es variable.",
  uint16: "Entero sin signo de 16 bits: 0 a 65535; ocupa 2 bytes de RAM cuando es variable y se emula en PIC16F887.",
  uint32: "Entero sin signo de 32 bits. Puede utilizarse como constante; consulta los límites del backend para variables.",
  int8: "Entero con signo de 8 bits: -128 a 127.",
  int16: "Entero con signo de 16 bits: -32768 a 32767.",
  Fixed: "Punto fijo decimal: `Fixed[int16, 2]` guarda 25.37 como el entero 2537 (escala 10^n). Suma y resta son enteras; el producto usa un intermedio de 16 bits (base de 8 bits por ahora, #32). Sin float, sin RAM extra.",
  QFixed: "Punto fijo binario: `QFixed[int8, 4]` guarda 1.5 como 24 (escala 2^n). Reescalar al multiplicar es un desplazamiento: para PID, filtros y control de motores.",
  Const: "Constante resuelta en compilación, por ejemplo `LIMITE: Const[uint8] = 10`.",
  CLOCK_HZ: "Forma manual de declarar la frecuencia del sistema en Hz para los cálculos de tiempo: no configura el oscilador. Prefiere `Clock: Internal 4MHz`.",
  CLOCK: "Fuente del reloj del sistema: `CLOCK: Internal` (oscilador interno, 4 MHz si no hay FREQUENCY) o `CLOCK: Crystal`, `External`, `Resonator`, `RC`. La frecuencia va en `FREQUENCY: 8MHz`. Con un oscilador externo, RA7 y RA6 dejan de estar disponibles como E/S. No combinar con CLOCK_HZ.",
  FREQUENCY: "Frecuencia de la fuente de reloj: `FREQUENCY: 11.0592MHz`. Acepta literales con unidad (`8MHz`, `32.768kHz`, `8e6Hz`) y expresiones constantes (`16MHz / 2`, `8 * MHz`). El compilador la valida contra los modos del dispositivo.",
  OSC_MODE: "Modo del oscilador externo: `Auto` (el que corresponde a la frecuencia) o uno del dispositivo (`LP`, `XT`, `HS`, `EC`, `RC` en el PIC16F887).",
  PLL: "Multiplicador de la PLL del dispositivo: `PLL: 4`, `PLL: On` u `Off`. FOSC = SOURCE_FREQ * PLL / CLOCK_DIVIDER. El PIC16F887 no tiene PLL.",
  CLOCK_DIVIDER: "Divisor de la frecuencia del reloj: `CLOCK_DIVIDER: 2`; debe ser exacto y estar entre los del dispositivo.",
  CLOCK_OUTPUT: "`CLOCK_OUTPUT: On` saca el reloj por CLKOUT (RA6 en PIC16F887 con Internal o RC) y ocupa el pin.",
  FAIL_SAFE_CLOCK: "`FAIL_SAFE_CLOCK: On` activa el monitor de fallas del oscilador (FCMEN); aplica a los modos de oscilador externo.",
  CLOCK_SWITCHING: "`CLOCK_SWITCHING: On` activa el arranque en dos velocidades (IESO); aplica a LP, XT y HS.",
  SOURCE_FREQ: "Constante del compilador: frecuencia de la fuente de reloj, en Hz.",
  FOSC: "Constante del compilador: frecuencia del sistema, en Hz (sin PLL ni divisores es SOURCE_FREQ).",
  FCY: "Constante del compilador: frecuencia del ciclo de instruccion, en Hz (FOSC / 4 en PIC16).",
  Internal: "Oscilador interno: solo las frecuencias que el dispositivo configura por registro (PIC16F887: de 31 kHz a 8 MHz).",
  Crystal: "Cristal de cuarzo en OSC1/OSC2; PyxPic elige LP, XT o HS segun la frecuencia y reserva RA7 y RA6.",
  External: "Senal de reloj externa en CLKIN (modo EC en el PIC16F887): reserva RA7 y deja RA6 libre.",
  Resonator: "Resonador ceramico en OSC1/OSC2: usa los mismos modos que un cristal.",
  RC: "Oscilador resistencia-capacitor externo; la frecuencia es la declarada en FREQUENCY.",
  Secondary: "Oscilador secundario (Timer1): solo en dispositivos que lo admiten como reloj del sistema.",
  MHz: "Unidad de frecuencia: 1 000 000 Hz, resuelto en compilacion. Tambien como sufijo: `8MHz`.",
  kHz: "Unidad de frecuencia: 1000 Hz, resuelto en compilacion. Tambien como sufijo: `32kHz`.",
  Hz: "Unidad de frecuencia, en hercios. Tambien como sufijo: `32768Hz`.",
  PIC16F887: "Dispositivo de destino: se declara con `from pyxpic.device import PIC16F887`.",
  ADC: "ADC de 10 bits. `ADC.start()` configura el periférico y `ADC.read(AN0)` lee un canal.",
  AN0: "Canal analógico AN0, asociado a RA0 en PIC16F887.",
  PWM1: "PWM del módulo CCP1 (pin RC2). `PWM1.start(frequency=1000)` fija el periodo exacto; `PWM1.duty(v)` toma cuentas de 10 bits (0 a 1023), no un porcentaje.",
  PWM2: "PWM del módulo CCP2 (pin RC1). Comparte Timer2 con PWM1: un solo periodo por programa.",
  duty: "`PWM1.duty(v)` escribe el ciclo de trabajo en cuentas de TOSC x prescaler (10 bits); el periodo completo tiene 4 x (PR2 + 1) cuentas.",
  EEPROM: "EEPROM de datos de 256 bytes. `EEPROM.read(a)` lee un byte; `EEPROM.write(a, v)` escribe y espera hasta 6 ms; `EEPROM.start_write(a, v)` no espera.",
  UART: "EUSART asíncrono: `UART.start(baud=9600)` configura transmisión y recepción.",
  ord: "`ord('A')` es 65: el código ASCII de un carácter, resuelto al compilar (sin costo en el PIC). Úsalo para comparar bytes: `if c == ord('A'):`.",
  SPI: "SPI maestro (SCK RC3, SDI RC4, SDO RC5): `SPI.start(freq=1000000, mode=0)` y `SPI.transfer(b)`, que envía y devuelve el byte recibido. El chip select es un pin tuyo.",
  I2C: "I2C maestro por hardware (SCL RC3, SDA RC4, con resistencias de pull-up externas): `I2C.start(freq=100000)`, `begin`, `write`, `read`, `restart` y `end`.",
  begin: "`I2C.begin()` genera la condición de START y espera a que termine.",
  restart: "`I2C.restart()` genera un START repetido, sin soltar el bus.",
  end: "`I2C.end()` genera la condición de STOP y espera a que termine.",
  CMP1: "Comparador C1: `CMP1.start(negative=..., positive=...)`; `CMP1.out()` es True cuando V(+) > V(-); `CMP1.stop()`.",
  CMP2: "Comparador C2: `CMP2.start(negative=..., positive=...)`; `CMP2.out()` es True cuando V(+) > V(-); `CMP2.stop()`.",
  CVREF: "Referencia de tensión interna: `CVREF.start(step=8, low_range=False)`, `CVREF.set(n)` con n de 0 a 15 y `CVREF.stop()`.",
  transfer: "`SPI.transfer(b)` envía un byte por SDO y devuelve el que llega a la vez por SDI.",
  pause: "`pause(500ms)` espera una cantidad de milisegundos (también `pause(500)`); consulta el costo y los límites de `pyxpic.system.time`.",
  every: "`TMR2.every(20ms)` configura Timer2 para un periodo exacto (prescaler, PR2 y postscaler se resuelven al compilar).",
  read: "Lectura del periférico. `ADC.read(AN0)` devuelve uint16; `UART.read()` recibe un byte y espera si es necesario.",
  start: "Configura e inicia el periférico. Los parámetros dependen de si se usa ADC, UART o PWM.",
  write_text: "`UART.write_text(texto)` transmite texto ASCII y f-strings soportados sin reservar un búfer de texto completo en RAM.",
  sending: "`UART.sending()` indica si el registro de desplazamiento de transmisión sigue ocupado.",
};

/** Ayuda al pasar el cursor sobre una palabra de PyxPic BASIC (sin distinguir mayusculas). */
const basicInfo = {
  device: "`DEVICE PIC16F887`: el PIC para el que esta escrito el programa. Obligatorio.",
  clock: "`CLOCK INTERNAL 8MHZ` o `CLOCK CRYSTAL 11.0592MHZ [MODE HS]`: la fuente (INTERNAL, CRYSTAL, EXTERNAL, RESONATOR, RC) y su frecuencia como literal con unidad. Con un oscilador externo RA6 y RA7 son del oscilador.",
  setfreq: "`SETFREQ K31`, `K125`, `K250`, `K500`, `M1`, `M2`, `M4`, `M8`, `M16`, `M32` o `MDEFAULT`: cambia inmediatamente el oscilador interno; el Device Pack valida si el PIC admite esa frecuencia.",
  pll: "`PLL 4`: multiplicador de la PLL del dispositivo (el PIC16F887 no tiene).",
  clockdivider: "`CLOCKDIVIDER 2`: divisor de la frecuencia del reloj (el PIC16F887 no tiene).",
  clockoutput: "`CLOCKOUTPUT ON`: saca el reloj por CLKOUT (RA6 con INTERNAL o RC en el PIC16F887).",
  failsafe: "`FAILSAFE ON`: monitor de fallas del oscilador externo (FCMEN).",
  clockswitching: "`CLOCKSWITCHING ON`: arranque en dos velocidades (IESO) con LP, XT o HS.",
  baud: "`BAUD 9600`: la velocidad de la UART (8N1) para SERTXD, SERRXD y UART.write; sin esta linea son 9600. No se combina con UART.start.",
  symbol: "`SYMBOL k = 5` (constante), `SYMBOL x = b3` (otro nombre para una variable) o `SYMBOL led = D.0` (un pin).",
  dim: "`DIM x AS BYTE|WORD|BIT` y `DIM t(16) AS BYTE` (arreglo). Las variables `b0`..`b27` (BYTE) y `w0`..`w13` (WORD) existen sin declarar y no se solapan.",
  high: "`HIGH pin`: pone el pin en alto. El pin pasa a ser salida al empezar el programa.",
  low: "`LOW pin`: pone el pin en bajo.",
  toggle: "`TOGGLE pin`: invierte el pin.",
  pause: "`PAUSE ms`: espera exacta al ciclo, con una constante o una variable.",
  pauseus: "`PAUSEUS us`: espera en microsegundos (una constante).",
  readadc: "`READADC canal, b0`: lee el canal ANn y guarda los 8 bits de arriba de los 10.",
  readadc10: "`READADC10 canal, w3`: lee los 10 bits en una variable WORD.",
  read: "`READ direccion, b0`: lee un byte de la EEPROM de datos.",
  write: "`WRITE direccion, valor`: escribe un byte en la EEPROM de datos (espera hasta 6 ms).",
  pwmout: "`PWMOUT C.2, periodo, ciclo`: PWM1 en C.2 o PWM2 en C.1; el periodo es PR2 (0 a 255) y el ciclo de trabajo tiene 10 bits.",
  sertxd: "`SERTXD(\"x = \", #b0, CR, LF)`: envia por la UART (9600 8N1): textos, #valor en decimal, CR, LF y bytes.",
  serrxd: "`SERRXD(b0)`: espera un byte por la UART y lo guarda en una variable BYTE.",
  gosub: "`GOSUB etiqueta`: llama a una subrutina (la etiqueta termina en `RETURN`); cuenta en la pila de hardware.",
  interrupt: "`ON INTERRUPT etiqueta`: la etiqueta (que termina en RETURN) es la rutina de interrupcion; `ENABLE INTERRUPTS` sube GIE y la fuente se habilita aparte (TMR2.interrupt_on, INTCON.T0IE.set...).",
  asm: "`ASM nombre ... END ASM`: una rutina en ensamblador PIC-AS, que se llama con `GOSUB nombre`; usa las variables por su nombre y termina en RETURN.",
  enable: "`ENABLE INTERRUPTS`: sube GIE (`DISABLE INTERRUPTS` lo baja).",
  select: "`SELECT CASE variable ... CASE 1, 2 ... CASE 5 TO 9 ... CASE ELSE ... END SELECT`.",
};

const members = {
  ADC: ["start", "select", "go", "done", "result", "read"],
  EEPROM: ["read", "write", "start_write", "busy", "failed"],
  PWM1: ["start", "duty", "stop"],
  PWM2: ["start", "duty", "stop"],
  SPI: ["start", "transfer"],
  I2C: ["start", "begin", "restart", "end", "write", "read"],
  CMP1: ["start", "out", "stop"],
  CMP2: ["start", "out", "stop"],
  CVREF: ["start", "set", "stop"],
  UART: ["start", "write", "read", "send", "recv", "tx_ready", "rx_ready", "sending", "overrun", "framing_error", "clear_overrun", "write_text", "write9", "send9", "read9", "recv9"],
};

/** Palabras que se sugieren en un programa BASIC; despues de `OBJETO.` van los metodos del SDK. */
const basicWords = ["DEVICE", "CLOCK", "SETFREQ", "BAUD", "SYMBOL", "DIM", "AS", "BYTE", "WORD", "BIT", "LET", "IF", "THEN", "ELSE", "ELSEIF", "ENDIF", "FOR", "TO", "STEP", "NEXT", "DO", "LOOP", "WHILE", "WEND", "UNTIL", "SELECT CASE", "CASE", "END SELECT", "GOTO", "GOSUB", "RETURN", "EXIT", "END", "HIGH", "LOW", "TOGGLE", "OUTPUT", "INPUT", "PAUSE", "PAUSEUS", "READADC", "READADC10", "READ", "WRITE", "PWMOUT", "SERTXD", "SERRXD", "ON INTERRUPT", "ENABLE INTERRUPTS", "DISABLE INTERRUPTS", "ASM", "END ASM", "AND", "OR", "XOR", "NOT", "MOD", "INTERNAL", "CRYSTAL", "EXTERNAL", "RESONATOR", "RC", "MODE", "PLL", "CLOCKDIVIDER", "CLOCKOUTPUT", "FAILSAFE", "CLOCKSWITCHING", "MHZ", "KHZ", "HZ", "CR", "LF", "TAB"];

function basicCompletions(prefix) {
  const match = /\b(ADC|UART|EEPROM|PWM[12])\.\w*$/i.exec(prefix);
  if (match) return members[match[1].toUpperCase()];
  if (/\.\w*$/.test(prefix)) return [];
  return basicWords;
}

function completions(prefix) {
  const match = /\b(ADC|UART|EEPROM|PWM[12]|SPI|I2C|CMP[12]|CVREF)\.\w*$/.exec(prefix);
  if (match) return members[match[1]];
  if (/\.\w*$/.test(prefix)) return [];
  return ["uint8", "uint16", "uint32", "int8", "int16", "int32", "Fixed", "QFixed", "Const", "CLOCK", "FREQUENCY", "OSC_MODE", "PLL", "CLOCK_DIVIDER", "CLOCK_OUTPUT", "FAIL_SAFE_CLOCK", "CLOCK_SWITCHING", "Internal", "Crystal", "External", "Resonator", "RC", "Secondary", "SOURCE_FREQ", "FOSC", "FCY", "MHz", "kHz", "Hz", "CLOCK_HZ", "ord"];
}

function isPyxPic(text) {
  return /^\s*from\s+pyxpic(?:\.[A-Za-z_]\w*)+\s+import\s+|^[ \t]*#pragma[ \t]+device[ \t]/m.test(text);
}

function declaredDevice(text) {
  // Python: from pyxpic.device import PIC16F887; BASIC: DEVICE PIC16F887. El nombre puede acabar en letra (16F628A).
  const pragma = /^[ \t]*#pragma[ \t]+device[ \t]+(?:PIC)?(\d+[A-Z]+\d+(?:[A-Z]+\d+)?[A-Z]?)\b/m.exec(text);
  if (pragma) return `PIC${pragma[1].toUpperCase()}`;
  const match = /^\s*from\s+pyxpic\.device\s+import\s+(PIC\d+[A-Z]+\d+[A-Z]?)\s*$/m.exec(text) || /^\s*DEVICE\s+(PIC\d+[A-Z]+\d+[A-Z]?)\s*(?:'.*)?$/im.exec(text);
  return match ? match[1].toUpperCase() : undefined;
}

function diagnostics(text, file) {
  const prefix = `${file}:`;
  const items = [];
  for (const line of text.split(/\r?\n/)) {
    if (line.startsWith(prefix)) {
      const match = /^(\d+):(\d+): (error|warning)\[([^\]]+)\]: (.+)$/.exec(line.slice(prefix.length));
      if (match) items.push({ line: Number(match[1]) - 1, column: Number(match[2]) - 1, severity: match[3], code: match[4], message: match[5] });
      continue;
    }
    // las lineas "  causa: ..." y "  solucion: ..." explican el diagnostico anterior
    const detail = /^ {2}(causa|solucion): (.+)$/.exec(line);
    if (detail && items.length) items[items.length - 1][detail[1] === "causa" ? "cause" : "fix"] = detail[2];
  }
  return items;
}

/** Los diagnosticos de `pyxpic check --format json` (version 1): con fase (sintaxis o semantica), causa y solucion y el rango completo. */
function diagnosticsFromJson(text) {
  let report;
  try {
    report = JSON.parse(String(text));
  } catch {
    return undefined;
  }
  if (!report || report.version !== 1 || !Array.isArray(report.diagnostics)) return undefined;
  return report.diagnostics.map((d) => ({
    line: d.range.start.line - 1,
    column: d.range.start.column - 1,
    endLine: d.range.end.line - 1,
    endColumn: d.range.end.column - 1,
    severity: d.severity,
    code: d.code,
    message: d.message,
    cause: d.cause || undefined,
    fix: d.fix || undefined,
    phase: d.phase,
  }));
}

/** El texto de un diagnostico para el panel Problemas: el error, por que pasa y que hacer. */
function describeDiagnostic(item) {
  return [item.message, item.cause ? `Causa: ${item.cause}` : "", item.fix ? `Solución: ${item.fix}` : ""].filter(Boolean).join("\n");
}

/** La etapa que lo encontro, para el origen en Problemas. */
function diagnosticSource(item) {
  return item.phase === "syntax" ? "PyxPic · sintaxis" : item.phase === "semantic" ? "PyxPic · semántica" : "PyxPic";
}

module.exports = { info, basicInfo, isPyxPic, diagnostics, diagnosticsFromJson, describeDiagnostic, diagnosticSource, completions, basicCompletions, projectTools, declaredDevice };
