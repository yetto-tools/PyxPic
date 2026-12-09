# Plan: PIC18 y encapsulados TQFP/QFN en el Code Configurator

**Estado: fases A a F hechas; falta la revisión final (impeccable).** Alcance: la familia PIC18F clásica del pack `PIC18Fxxxx_DFP`
(18F1220/1320, 18F2xx/4xx, 18F2455/4550, 18F4520, 18F4620…; 216 PIC con sus versiones LF) y TQFP/QFN en la Package View
para todas las familias. El compilador PyxPic no tiene backend PIC18 (#108): para PIC18 el configurador genera C para XC8.

## Regla: todo lo útil sale del `.atpack`; lo que no está, del datasheet (verificado y citado)

Revisión completa del pack (`PIC18Fxxxx_DFP 1.8.178`, y los de PIC16 y PIC10/12):

| Archivo del `.atpack` | Qué se usa | Fiable para validar |
|---|---|---|
| `edc/<PIC>.PIC` registros, campos, fusibles, patas | Todo el configurador | Sí |
| `edc` `<edc:DeviceIDSector>` | Device ID y revisiones de silicio (tarjeta Configuración; verificación con el K150) | Sí |
| `edc` `edc:arch` | Arquitectura: solo la gama media de 14 bits es configurable hoy | Sí |
| `.pdsc` | Datasheet, erratas, manuales por periférico (botones Datasheet/Erratas y "?"), características (ADC n/m, DAC…) | Sí |
| `xc8/pic/dat/ini/<pic>.ini` | Erratas de silicio que XC8 corrige solo (FASTINTS, DAW…), memorias | Sí |
| `edc` `<edc:Oscillator>` | Se guarda como dato | **No**: son rangos del simulador (16F88: 40 MHz; su datasheet dice 20 MHz) |
| `edc` `<edc:Power>` | Se muestra como "VDD de las herramientas" | **No**: es el rango de programación (16F628A: 6.0 V; opera hasta 5.5 V) |
| `edc` `<edc:Programming>` | Umbral de LVP | `haslvp2` no significa "admite LVP" (el 16F887 no lo trae) |
| `hwtools/` | Nada útil (cabeceras de depuración ICD) | — |

No está en ningún archivo del pack, y por eso va en `devices/<pic>/` con cita al datasheet: pinouts TQFP/QFN (el EDC
trae una sola lista de patas, la del encapsulado DIP en los PIC18), límites de frecuencia por modo de oscilador, árbol de
reloj con PLL, tablas PCFG, curva VDD-frecuencia, VBOR y capacitores del cristal.

## Fases

**A · Todo lo útil del `.atpack`** (hecha). Device ID y revisiones, erratas de XC8, arquitectura, y la detección de packs
nuevos sin reiniciar.

**B · Encapsulados PIC18 desde los datasheets** (hecha). Los 25 datasheets de la familia se bajan con los enlaces del
`.pdsc` a `docs/datasheets/` (fuera de git). `devices/pins_from_datasheet.js` lee la tabla "PINOUT I/O DESCRIPTIONS" y
escribe `devices/<pic>/pins.json` con todos los encapsulados de 18 PIC: 18F2455/2550/4455/4550 (PDIP28; PDIP40, QFN44,
TQFP44), 18F2420/2520/4420/4520 (SPDIP28, QFN28; PDIP40, QFN44, TQFP44), 18F2525/2620/4525/4620 (SPDIP28; PDIP40, QFN44,
TQFP44), 18F242/252/442/452 (PDIP28, SOIC28; PDIP40, PLCC44, TQFP44) y 18F1220/1320 (PDIP18, SSOP20, QFN28). Comprueba
que cada encapsulado tenga cada pata una sola vez y que la columna DIP coincida con el EDC. Donde pdftotext desordena la
tabla (18F452, 18F1220) las filas van escritas a mano desde la tabla y los diagramas, y la herramienta avisa de cada
diferencia con lo que leyó. Estas carpetas no tienen `device.json`: el compilador y el visor de pinout las ignoran.
Los límites del oscilador y la alimentación de PIC18 pasan a la fase E (el PLL cambia el esquema de `oscillator.json`, y
el datasheet del 4550 se contradice: XT hasta 1 MHz en la tabla 28-8 y cristales de 4 MHz en la tabla 2-2).

**C · Capa de datos PIC18** (hecha; `chip.js`, todo deducido de los registros del EDC). Los 216 PIC18 del pack se
cargan sin errores:
- GPIO con LATx (TYPE_D); pull-ups de PORTB en INTCON2.nRBPU.
- TMR0 en T0CON (8/16 bits), TMR1/TMR3 con RD16, y T3CCPx (qué timer usan los CCP).
- ADC con ADCON2 (ADCS, ACQT, ADFM) y VCFG de 2 bits. Tablas PCFG de 4 bits leídas de 19 datasheets (13, 11, 12 y 16 canales,
  más la del 87x, que comparten el 18F452, el 18F248 y el 18FXX39) y PCFG de un bit por pata en el 18F1220/1320: el ADC es
  configurable en 196 de 216. Quedan sin tabla el 18F1230/1330, el 18F2331/4431 (ADC de alta velocidad) y el 18F6310/8410
  (tabla ilegible en el PDF).
- Interrupciones con prioridad (RCON.IPEN, GIEH/GIEL, bit IP de cada fuente; INT0 siempre alta) e INT0/INT1/INT2 con flanco.
- EUSART con BAUDCON o BAUDCTL y varias EUSART (68 PIC tienen dos); ECCP con apagado automático (ECCPxAS) y banda muerta
  (PWMxCON); EEPROM con CFGS y EEADRH.
- Oscilador: el fusible se llama OSC en los PIC18 antiguos; INTIO1/INTIO2; PLL; CLKO en RA6 según la descripción del EDC; y
  qué oscilador usa el USB en el 18F4550 (INTOSC_HS).

**D · Generadores C para XC8** (hecha: 18F4550, 18F4520, 18F452, 18F1220, 18F2550 y 18F8722 compilan con XC8 4.00 con todos sus
módulos; TMR0 de 8/16 bits, TMR3, prioridades, INT0-2, EUSART con BAUDCON, ECCP, EEPROM con CFGS, ADC con ACQT) con la API de MCC Classic: `INTERRUPT_InterruptManagerHigh/Low`
(`__interrupt(high_priority)` / `low_priority`), macros de pata sobre LATx, el resto de módulos. Python/BASIC deshabilitados
para PIC18.

**E · Reloj con PLL y límites eléctricos** (hecha: rangos del parámetro 1A de 108 PIC18 leídos de 22
datasheets; Fosc con PLLDIV/96 MHz/CPUDIV en el 18F4550 y HSPLL ×4 en el resto; y los datos eléctricos de los 108 PIC18F con
`devices/electrical_from_datasheet.js`: VDD 4,2-5,5 V hasta la FMAX de la gráfica voltaje-frecuencia industrial, FMAX menor
fuera del modo microcontrolador (memoria externa) y VBOR de cada BORV, con los valores solo de PIC18LF como reservados.
Los PIC18LF tienen otra curva y quedan sin datos. Los suplementos 2423/4523, 2458/4553, 6393/8493 y 8723 no traen VBOR) (`oscillator.json` y `datasheet.json` de PIC18, con página): cristal → PLLDIV → PLL de 96 MHz → CPUDIV → Fosc y 48 MHz para USB en el 4550;
PLL x4 en el 4520. El System Module calcula Fosc y valida la combinación.

**F · Package View con varios encapsulados** (hecha: todos los PIC18F del pack tienen sus encapsulados del datasheet, y PIC16 sus TQFP/QFN/SOIC/SSOP; las versiones LF
no: el configurador busca `devices/pic18lf…`, así que un PIC18LF muestra solo el orden de patas del EDC. Las tablas de 64/80 patas con varias columnas (18FXX20, 6525-8621, 6585-8680) llevan la alimentación escrita y comprobada contra su fila; 6628/6723/8628/8723 salen de DS39894B y 18FXX8 de DS41159E con las filas escritas en el orden de -raw): solo se ofrecen los encapsulados con datos válidos (cada pata de 1 a N una vez); si el PIC tiene uno, no hay selector; un proyecto con un encapsulado que ya no existe vuelve al primero. selector PDIP/TQFP/QFN en la Package View y en la Grid View, dibujo
cuadrado de 4 lados para QFP/QFN con patas NC, número de pata por encapsulado. También TQFP44/QFN44 del 16F887 y 16F877A.
Sin datos del encapsulado no se inventa: se muestra solo el orden del EDC.

## Verificación

Pruebas por bloque; proyectos generados compilados con XC8 4.00 y el DFP de PIC18; capturas con
`npm run test:visual` a todas las resoluciones (escenarios PIC18 y TQFP); revisión impeccable al final.
