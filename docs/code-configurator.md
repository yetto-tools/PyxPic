# PyxPic Code Configurator (tipo MCC)

**Estado: implementado en la extensión de VS Code (rama `feat/like-mcc`).** Un configurador visual que se usa como el
MPLAB Code Configurator (MCC) de Microchip, pero también con los PIC clásicos que MCC no reconoce (16F876A, 16F877A,
16F887, 16F628A, 16F84A, 12F675…). Se eligen el reloj, los fusibles, las patas y los periféricos con formularios, y el
configurador genera el código:

- **C (estilo XC8)** con controladores como `gpio.c`, `uart.c`, `timer0.c` y `pwm1.c` en `drivers/`, e inicialización en `system_init.c` y `system_init.h`.
  Expone funciones como `SYSTEM_Initialize()`, `LED_SetHigh()` y `EUSART_Write()`. Compila con PyxPic y con XC8.
- **Python** y **BASIC** de PyxPic: un bloque entre marcas al principio de `main.py` o `main.bas`.
- **Ensamblador PIC-AS**: los fusibles y una subrutina `mcc_initialize` con las escrituras de registro.

## Cómo se usa

| Comando | Qué hace |
|---|---|
| `PyxPic: Nuevo proyecto (asistente tipo MPLAB)` | Asistente: proyecto nuevo (PIC, destino, lenguaje, reloj, carpeta), **importar un proyecto de MPLAB X** (lee `nbproject/configurations.xml`) o partir de un **`.hex`** ya compilado («Prebuilt» de MPLAB) |
| `PyxPic: Abrir Code Configurator (tipo MCC)` | Abre el configurador de la carpeta del proyecto (también con el botón de la vista Acciones). Si no hay `pyxpic.mcc.json`, pregunta el PIC |
| `PyxPic: Code Configurator: volver a leer los DFP de Microchip` | Vuelve a buscar los `.atpack` (después de descargar uno nuevo) |

La ventana tiene la distribución de MCC:

- **Project Resources** (arriba a la izquierda): *System Module* (reloj y bits de configuración), *Pin Module*,
  *Interrupt Module* y los periféricos agregados (✕ para quitarlos).
- **Device Resources** (abajo a la izquierda): los periféricos **que tiene ese PIC** (＋ para agregarlos). Un PWM agrega
  TMR2 solo; PWM1 y CCP1, o I2C y SPI, comparten hardware y no se pueden usar a la vez.
- **Composer** (centro): el formulario del módulo (*Easy Setup*) con los valores calculados en vivo (periodo real y error
  de un timer, baudios reales y error %, frecuencia y resolución del PWM, TAD del ADC…) y la pestaña *Registers* con
  el valor de cada registro que escribe.
- **Package View** (derecha): el encapsulado con el uso de cada pata; un clic ofrece GPIO entrada/salida o canal ANx.
- **Pin Manager: Grid View** (abajo): filas = funciones de cada módulo, columnas = patas por puerto. 🔓 disponible
  (clic para asignar), 🔒 asignada, ⚠ conflicto. Sin PPS, cada función periférica tiene una sola pata posible.
- **Pin Module**: nombre propio de cada pata (genera `LED_SetHigh()`, `LED_Toggle()`…), salida o entrada, nivel inicial,
  analógica, pull-up e interrupción por cambio (lo que el PIC tenga).
- **Registers**: todos los registros que se escriben, en hexadecimal y binario, con sus campos y qué módulos los tocan.
- **Notifications**: errores y avisos (conflictos de patas, baudios con más de ±2 % de error, TAD corto, la tabla PCFG que
  deja patas analógicas de más…).

Elige **Destino** y **Lenguaje** antes de usar **Generate**. Un lenguaje distinto al del programa principal se genera
en `mcc_examples/<lenguaje>/` con su propio manifiesto de proyecto. `main.c` se crea solo la primera vez (es del usuario). Si un
archivo de `drivers/` se editó a mano desde la última generación, pregunta antes de sobrescribirlo (con
«Ver diferencias», como el *merge* de MCC); los de un periférico que se quitó se borran. En C agrega
`sources = ["drivers/*.c"]` a `pyxpic.toml`; en Python/BASIC los fusibles van a `[target.mcc]`.

La configuración se guarda en **`pyxpic.mcc.json`** (el equivalente del `.mc3` de MCC) junto al proyecto: al volver a abrir
el configurador queda todo como se dejó.

## En un proyecto que ya existe

`PyxPic: Abrir Code Configurator` con un archivo del proyecto abierto toma la carpeta del `pyxpic.toml` más cercano y:

- **Detecta** el programa principal (`main` de `pyxpic.toml`, o el archivo activo), su lenguaje (`.c`, `.py`, `.bas`,
  `.s`) y su PIC (`// PIC: 16F887`, `from pyxpic.device import PIC16F887`, `DEVICE PIC16F887`, `PROCESSOR 16F887` o el
  `device` de un perfil). Si el PIC está en los DFP no pregunta nada.
- **Parte de lo que el código ya declara** (solo la primera vez, cuando todavía no hay `pyxpic.mcc.json`): los fusibles
  (`#pragma config`, `CONFIG`, `config = {...}` de `pyxpic.toml`), el reloj (`_XTAL_FREQ`, `CLOCK`/`FREQUENCY`/`OSC_MODE`,
  `CLOCK CRYSTAL 20MHZ MODE HS`) y, en Python y BASIC, las patas que el programa usa como entrada o salida (así el Pin
  Manager las muestra ocupadas). Un aviso dice qué se importó. Los periféricos que el código configura a mano no se
  importan (tampoco lo hace MCC): se agregan en *Device Resources*.
- **Generate respeta tu código**:
  - **C**: `drivers/` se agrega a `sources`; el main que ya tenías no se reemplaza. Pide permiso para
    comentar los `#pragma config` y `#define _XTAL_FREQ` de tus `.c` (ahora están en `device_config`) y para agregar
    `#include "drivers/system_init.h"` y `SYSTEM_Initialize();` al principio de `main()`. Los proyectos que ya tienen
    controladores generados con los nombres anteriores conservan sus rutas al regenerar.
  - **Python/BASIC**: el bloque entre marcas va arriba (después del docstring y los comentarios iniciales) y reemplaza
    las líneas de dispositivo y reloj que ya había. Si el programa ya tiene su `@init_device` (solo puede haber uno), el
    bloque define `mcc_initialize()` sin decorador y tu función la llama en su primera línea.
  - **Ensamblador**: el bloque (fusibles `CONFIG` y la subrutina `mcc_initialize` con `BANKSEL`/`movlw`/`movwf`) va después
    de `#include <xc.inc>` y los `CONFIG` anteriores se comentan; el programa la llama con `call mcc_initialize`.
  - Regenerar reemplaza solo lo que está entre las marcas.

Verificado con los ejemplos del repositorio: `examples/c/dino.c` (16F887, I2C a mano) y
`examples/python/temporizadores/timer_blink.py` compilan después de agregarles la EUSART con el configurador.

## Periféricos

| Módulo | C (API) | Python/BASIC |
|---|---|---|
| System | `#pragma config`, `_XTAL_FREQ`, `OSCILLATOR_Initialize()` (IRCF del oscilador interno) | `CLOCK`/`FREQUENCY`/`OSC_MODE` y `[target.mcc]` |
| Pin Module | `PIN_MANAGER_Initialize()`, macros por pata, `PIN_MANAGER_IOC()` | `RB0.output()`…, pull-ups e IOC por registros |
| TMR0 / TMR1 / TMR2 | `TMRx_Initialize/ReadTimer/WriteTimer/Reload/SetInterruptHandler/HasOverflowOccured` | `TMRx.start(...)`, `set`, `interrupt_on` |
| ADC | `ADC_GetConversion(canal)`, `adc_channel_t` con los nombres de las patas | `ADC.start()` |
| EUSART/USART | `EUSART_Read/Write/is_tx_ready…`, por sondeo o con buffers por interrupción; `putch`/`getch` para `printf` | `UART.start(baud=…)` |
| PWM1/PWM2 | `PWMx_LoadDutyValue(10 bits)` (frecuencia = periodo de TMR2) | `PWMx.start(prescaler, period, duty)` |
| CCP1/CCP2 | captura o comparación con TMR1 | registros |
| MSSP | I2C maestro (`I2C_Write1ByteRegister`, `I2C_ReadNBytes`…) o SPI maestro (`SPI_Exchange8bit`) | `I2C.start`, `SPI.start` |
| Comparadores, CVREF | `CMP_Initialize()`, `CMP_C1_GetOutputStatus()`, `VREF_Initialize()` | registros |
| EEPROM | `DATAEE_ReadByte` / `DATAEE_WriteByte` | `EEPROM` |
| INT | `EXT_INT_Initialize()`, `INT_SetInterruptHandler()` | registros |

`INTERRUPT_InterruptManager()` atiende todas las fuentes habilitadas (un solo vector en gama media) y llama a la ISR de
cada módulo; en `main()` se encienden GIE y PEIE con `INTERRUPT_GlobalInterruptEnable()` y
`INTERRUPT_PeripheralInterruptEnable()`, como en MCC.

En Python y BASIC se usa el SDK de PyxPic donde lo hay (todo en el 16F88x; GPIO y UART en los demás, que es lo que hoy
admite el backend PIC14) y, para el resto, `pyxpic.regs` con los mismos valores de registro que la versión en C.

## De dónde salen los datos (agregar un PIC = agregar datos)

El estado de cada PIC (qué existe en el .atpack, qué está documentado, qué está verificado contra el datasheet y qué
está probado) está en la **wiki técnica**: [`docs/wiki/README.md`](wiki/README.md), con una página por PIC. Se genera con
`node devices/wiki.js`; las pruebas se anotan en `docs/wiki/pruebas.json`.

El configurador **no tiene registros escritos a mano**. Funciona en cuatro capas (`vscode-pyxpic/mcc/`):

1. **Datos del chip** (`edc.js`, `chip.js`, `catalog.js`): lee el archivo **EDC** (`edc/<PIC>.PIC`, XML) de los Device
   Family Packs de Microchip (`~/.mchp_packs/*.atpack`, los packs de MPLAB X o `pyxpic.dfpPath`) y lo convierte a un JSON
   normalizado: cada SFR con sus campos de bit, las patas con sus funciones y las palabras de configuración con sus
   valores y descripciones. Con eso deduce los **bloques de hardware** que usa el generador:
   GPIO tipo A (TRIS/PORT), B (+ comparadores que apagar o tabla PCFG), C (+ ANSEL) o D (+ LAT); ADC por ANSEL o PCFG y
   ADCS repartido en uno o dos registros; USART o EUSART (BRG16); CCP o ECCP; SSP o MSSP (I2C maestro); oscilador interno
   con IRCF; pares de interrupción INTCON/PIEn/PIRn. Lo que el EDC no dice está en `mcc/variants/*.json`, por familia y
   con la fuente del datasheet: la tabla PCFG de los 16F87x/87xA.
   Del **`.pdsc`** del mismo pack salen el datasheet, las erratas y los manuales de referencia de cada periférico: los
   botones **Datasheet** y **Erratas** y el **?** de cada módulo (como en MCC) abren esos documentos de Microchip.
   **Sin valores fijos en el código**: lo que el `.atpack` no trae (los límites de frecuencia de cada modo del oscilador
   y las frecuencias del oscilador interno, que están en las tablas de características AC del datasheet) sale solo del
   Device Pack de PyxPic de ese PIC (`devices/<pic>/oscillator.json` y `device.json`, que citan la tabla). Con esos datos
   el configurador sugiere solo frecuencias válidas, muestra el rango con su fuente (ej. «XT: 100 kHz a 4 MHz · DS39582C
   tabla 17-3»), ajusta la frecuencia al cambiar de modo y marca un error que dice qué modo sí la admite. Si el PIC no tiene
   Device Pack, o el suyo dice que sus límites son típicos, el configurador **lo avisa** en vez de inventarlos y lleva a
   *Generar Device Pack desde un DFP* / *Editar Device Pack*.
   **Dónde están los `.atpack`**: comando `PyxPic: Device Family Packs de Microchip (.atpack)…` (también en Entorno y en el
   botón 📦 del configurador): lista los packs en uso con su ruta y cuántos PIC traen, y permite descargarlos, elegir otro
   `.atpack` o carpeta (se guarda en `pyxpic.dfpPath`) o volver a leerlos. Sin ningún pack, el configurador y el asistente
   lo dicen y ofrecen lo mismo.
   El encapsulado DIP verificado de PyxPic (`devices/<pic>/pins.json`) manda sobre el orden de patas del EDC.
2. **Modelo** (`state.js`, `calc.js`): `pyxpic.mcc.json`, los cálculos y la combinación de registros compartidos
   (`OPTION_REG` lo tocan TMR0 y las pull-ups; `ADCON1` el ADC y el Pin Module), con detección de choques.
3. **Generadores** (`modules/*.js`, uno por periférico, y `gen/`): C, Python y BASIC.
4. **Interfaz** (`panel.js`, `view.js`, `media/mcc.js`, `wizard.js`, `media/wizard.js`).

El catálogo se construye con los DFP instalados. Un periférico cuya variante falta (por ejemplo
un ADC con una tabla PCFG que todavía no está en `variants/`) aparece en *Device Resources* como no soportado en vez de
generar código dudoso.

## Qué compila con qué

| Arquitectura | XC8 / PIC-AS | PyxPic |
|---|---|---|
| Gama base de 12 bits (PIC10F200, PIC12F508, PIC16F57) | C / ASM | — |
| Gama media clásica (PIC12F675, PIC16F887) | C / ASM | BASIC / Python con un Device Pack de PyxPic en `devices/` |
| Gama media mejorada (PIC16F1827) | C / ASM | — |
| PIC18 (PIC18F4550, PIC18F4520, PIC18F452, PIC18F1220…) | C / ASM | — |

Verificado: los proyectos generados con todos los módulos compilan con PyxPic (16F887, 16F876A, 16F628A, en C, Python y
BASIC) y con XC8 4.00 (16F887, 16F876A, 16F628A, 16F877A, 16F737 y 16F88 en C; y los PIC18 18F4550, 18F4520, 18F452,
18F1220, 18F2550 y 18F8722 con todos sus módulos, con y sin prioridades de interrupción). Las palabras de configuración salen iguales en los tres
lenguajes.

## Límites conocidos

- La disponibilidad de periféricos depende del DFP y de los módulos del configurador. La asignación PPS de la gama media
  mejorada requiere configuración adicional. En PIC18, el reloj declarado indica la frecuencia de la CPU.
- PIC18: interrupciones con prioridad (Interrupt Module → "Usar prioridades"): dos gestores,
  `INTERRUPT_InterruptManagerHigh()` (0x0008) e `INTERRUPT_InterruptManagerLow()` (0x0018); INT0 siempre es alta.
- Los modos `CM` de los comparadores con `CMCON` se eligen por número (las patas de cada modo cambian de PIC a PIC).
- El 12F675, 12F629, 16F630 y otros PIC sin `OSCCON` guardan la calibración de fábrica del oscilador interno como `RETLW` en la última palabra de programa (`OSCHOW=RETLW` en el `.ini` de XC8). El arranque de XC8 y el de PyxPic la cargan en `OSCCAL` (`CALL` a esa palabra y `MOVWF OSCCAL`; el pack lo declara en `oscillator.json`, `internal.calibration`); el configurador no escribe nada y esa palabra no se programa. Un programa en ensamblador PIC-AS escrito a mano tiene que hacerlo él mismo.
- Al generar C, el configurador comprueba los nombres del código (registros, campos de `REGbits` y bits sueltos) contra la cabecera de XC8 de ese PIC, `xc8/pic/include/proc/<chip>.h` del `.atpack`, y avisa antes de escribir si alguno no existe (por ejemplo `ADRESH` en un ADC de 8 bits que solo tiene `ADRES`). Esa cabecera se extrae del `.atpack` solo para el PIC que se abre; sin ella no se comprueba nada. Con los 260 proyectos de la batería de pruebas (21 PIC, cada módulo solo y todos juntos) no da ningún aviso y todos compilan con `xc8-cc`.
- Un proyecto creado desde un `.hex` solo guarda el `.hex` y el PIC: no hay fuentes que configurar.
