# PIC16F84A

> Página generada por `node devices/wiki.js`. No se edita a mano: los datos están en `devices/pic16f84a/`, `vscode-pyxpic/mcc/variants/` y `docs/wiki/pruebas.json`.

**Estado: incompleto.** Arquitectura mid-range.

## Del .atpack

| Dato | Valor |
|---|---|
| Device Family Pack | PIC16Fxxx_DFP 1.9.176 |
| program words | 1024 |
| eeprom bytes | 64 |
| ram bytes | 68 |
| Device ID | 0x0560 |
| Datasheet | [PIC16F84A Datasheet](https://ww1.microchip.com/downloads/aemDocuments/documents/MCU08/ProductDocuments/DataSheets/35007C.pdf) |
| Erratas | [PIC16F84A Errata](https://ww1.microchip.com/downloads/aemDocuments/documents/OTH/ProductDocuments/Errata/80083b.pdf) |
| Compilador PyxPic | no: el código del configurador es para XC8 |

## Datos que el .atpack no trae

| Dato | Estado | Contenido | Fuente |
|---|---|---|---|
| Registros, fusibles y patas | ✅ verificado | 16 registros, 1 palabras de configuración | EDC del .atpack (PIC16Fxxx_DFP) |
| Encapsulados | ❌ falta | solo el orden de patas del EDC (PDIP18) | — |
| Rango de cada modo de oscilador | ✅ verificado | XT 100 kHz–4 MHz, RC 1 Hz–4 MHz, LP 1 Hz–200 kHz | DS35007C tabla 9-2 (p.56): XT 100 kHz–4 MHz, RC DC–4 MHz, LP DC–200 kHz, HS (-20) 1 MHz–20 MHz. XT/RC/LP en las filas del -04 y HS de 1 a 20 MHz en el -20. Leída a mano del datasheet |
| Oscilador interno | — no aplica | no tiene | — |
| ADC (entradas analógicas) | — no aplica | no tiene | — |
| Datos eléctricos (VDD, VBOR, capacitores) | ❌ falta | — | — |

## Pendiente

- **Encapsulados** (falta): Capítulo 1, tabla «Pinout I/O Descriptions»: número de pata en cada encapsulado (PDIP, SOIC, SSOP, QFN, TQFP).
- **Datos eléctricos (VDD, VBOR, capacitores)** (falta): Características eléctricas: D001 (VDD por frecuencia o gráfica VDD-frecuencia), D005/35 (VBOR) y tabla de capacitores del cristal.

## Pruebas

| Tipo | Qué | Resultado | Fecha | Evidencia |
|---|---|---|---|---|
| unitarias | el chip está en los fixtures de `npm test` (vscode-pyxpic/test/fixtures/mcc) | ok | — | `npm test` |
