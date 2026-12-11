# Terminal serial: `pyxpic monitor` (#72)

Lee un puerto serie (o la salida por UART de un programa en el simulador) y la muestra; lo que se escribe en la entrada estándar se envía al puerto. Todo es local: no se envía nada fuera del equipo.

```
pyxpic monitor --list [--format json]                  puertos disponibles
pyxpic monitor --port COM3 --baud 9600 [opciones]      terminal serial
pyxpic monitor --sim programa.py|.bas [--seconds N]    la UART del programa en el simulador (sin hardware)
```

Opciones: `--data-bits 5..8`, `--parity none|even|odd`, `--stop-bits 1|2`, `--flow none|rts|xon`, `--encoding ascii|utf8|hex`, `--timestamps` (`[MM:SS.mmm]` desde que empezó la sesión), `--log archivo`, `--filter REGEX`, `--format text|jsonl`, `--eol none|cr|lf|crlf`, `--send-encoding ascii|hex`, `--send-file archivo`, `--reconnect`. Con `--sim` también valen `--devices-dir`, `--project`, `--target`, `--device`, `--config` y `--no-opt`, como en `build`.

## Interfaz en VS Code (rediseño en prueba)

La vista «Terminal serial» ofrece conexión, registro y envío en el panel inferior. Permite elegir velocidades habituales o escribir una personalizada. El formato ASCII, UTF-8 o hexadecimal, las marcas de tiempo y el filtro se aplican al registro recibido sin reiniciar la sesión. El fin de línea, el envío hexadecimal y la reconexión automática se aplican al conectar. Se puede copiar o limpiar el registro, seguir el final y recorrer el historial de envíos con las flechas arriba y abajo. Si el monitor usa el mismo puerto que el grabador, desconéctalo antes de grabar.

Esta interfaz aún requiere revisión visual y pruebas con hardware.

## Errores

| Situación | Salida |
|---|---|
| Puerto inexistente | mensaje con el nombre y la pista `pyxpic monitor --list`, código 2 |
| Puerto ocupado o sin permiso | mensaje que lo dice, código 2 |
| Configuración no admitida | mensaje que sugiere otra velocidad u otros bits, código 2 |
| Desconexión a mitad de sesión | evento `closed`, código 3 (con `--reconnect` reintenta cada segundo) |

## Formato `--format jsonl`

Una línea JSON por evento, con `"version": 1`; agregar campos no sube la versión.

- `{"type":"data","t_ms":…,"hex":"48 6F","text":"Ho","bytes":2}`
- `{"type":"open"|"closed"|"waiting","message":"…"}`

`--list --format json` devuelve `{"version":1,"ports":[{"name","type", y vid/pid/producto en USB}]}`.

## Límites

- Sin UART por software todavía (#47): hace falta el puerto de hardware (RC6/RC7 en el PIC16F887).
- `--sim` reproduce lo que el programa envía; no modela un dispositivo conectado al RX.
- Gráficas, escáner I²C y decodificador de protocolos son entregas posteriores.

## Qué está probado y qué no (#72)

- **Probado:** la CLI (`monitor --list`, `--sim`, formatos, filtro, JSONL) y la vista de VS Code, que vive en el **panel inferior** (pestaña «Terminal serial», extensión 0.1.40): se abre, lista los puertos y muestra los errores de puerto ocupado o desconectado. `npm run test:vscode` la abre en un VS Code real.
- **No probado:** una sesión con un **puerto físico** (K150 con CP210x u otro adaptador). Hasta que se haga con hardware, el envío y la recepción reales, la desconexión en caliente y el puerto ocupado por otro programa solo están verificados contra el simulador y con procesos de prueba.
- **No existe:** el depurador de VS Code (paso a paso, registros). La información de depuración y el simulador de chip entero sí (`docs/depuracion.md`, etapas 1 y 2); la interfaz no.

Dependencia: crate `serialport` 4.10 (licencia MPL-2.0).
