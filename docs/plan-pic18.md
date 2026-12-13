# Plan: compilar PIC18F desde Python y BASIC (#108)

**Estado: fases A a D hechas y E a falta de la placa** (D: `pyxpic_pic18::compile` cubre el lenguaje, GPIO, registros, bits y esperas, y coincide con el intérprete de la IR; no genera periféricos, interrupciones, punteros, ensamblador en línea ni datos de EEPROM, y la RAM de locales no se solapa. `Sim` ejecuta el núcleo clásico; se comprueba con dos programas compilados por XC8 y con pruebas por instrucción; sin periféricos ni interrupciones). El codificador de `pyxpic-pic18` da los mismos bytes que `pic-as` de XC8 4.00 en todas las formas de las 75 instrucciones). El pack de cada PIC18 se genera al vuelo desde el `.atpack` (314 de 323 del DFP pasan `device validate`; fallan los de 64/80 patas con un puerto repetido en el EDC y el PIC18F14K22LIN). Contrastado: memoria contra los `.ini` de XC8 en los 323 y los fusibles del ejemplo en C contra el `.hex` de XC8 en el 18F2550. Falta revisar el pack contra DS39632E y tomar reloj máximo y VDD del EDC (hoy son iguales para todos: 40 MHz y 4,2 a 5,5 V). Primer chip: PIC18F2550. Primera meta: que `examples/python/pic18f2550` y
`examples/basic/pic18f2550` generen un `.hex` que haga lo mismo que `examples/c/pic18f2550` (XC8).

## Punto de partida

- El frontend y la IR (`pyxpic-frontend`, `pyxpic-ir`) no dependen del núcleo y se reutilizan.
- El backend solo admite `cpu.core = "pic14"` (`pyxpic_pic14::is_supported`) y el CLI llama a `pyxpic_pic14` directamente.
- `pyxpic-dfp` genera el pack de un PIC18 desde el `.atpack` (fase A). `devices/pic18f2550` solo tiene `pins.json`, `oscillator.json` y
  `datasheet.json`, que usa el Code Configurator.
- El Code Configurator ya lee los PIC18 del `.atpack` (ver [plan-pic18-configurator.md](plan-pic18-configurator.md)); genera C para XC8.

## Fases

Cada una termina con sus pruebas. Alcance de A a E: GPIO, esperas, registros y el lenguaje.

| Fase | Entrega | Cómo se comprueba |
|---|---|---|
| A. Device Pack | `pyxpic-dfp` genera el pack del 18F2550 (memoria, Access Bank y BSR, registros, configuración) y `device validate` lo acepta | contra el DFP y la hoja DS39632E |
| B. Instrucciones | crate `pyxpic-pic18`: codificador de las instrucciones PIC18 y direcciones de programa | cada codificación igual que `pic-as` |
| C. Simulador | simulador del núcleo PIC18 | programas pequeños con resultado conocido |
| D. Backend | IR → PIC18: aritmética, control de flujo, llamadas, RAM, arranque y esperas | intérprete de IR frente al simulador, como en PIC14 |
| E. CLI y reloj | elegir backend según `cpu.core`; `CLOCK` a `FOSC`, `PLLDIV` y `CPUDIV` | los dos ejemplos compilan y parpadean en la placa |
| F. Periféricos | UART, temporizadores, ADC, PWM, EEPROM, I2C y SPI, uno por uno | cada uno en simulador y en hardware |
| G. Otros PIC18F | más chips de la familia | un pack validado y un parpadeo por chip |

Queda fuera de este plan: interrupciones con prioridad, USB, `PIC18F-K/Q` y el backend de C para PIC18.

## Estado de la fase E

`pyxpic build` y `check` compilan Python y BASIC para el PIC18F2550 (solo ese chip). El reloj de la CPU sale de `FOSC`, `PLLDIV` y `CPUDIV`
tal como quedan en la configuración; sin pedirlo, `WDT` y `LVP` quedan en OFF, y `XINST = ON` se rechaza. Los bytes de configuración que
escribe XC8 coinciden con los de los ejemplos (PyxPic añade CONFIG5 a CONFIG7 sin protección) y el periodo del parpadeo coincide en el simulador (`crates/pyxpic-cli/tests/pic18.rs`, que necesita el
`.atpack`). Los modos con PLL no tienen todavía una prueba en hardware.

Falta: **el parpadeo en la placa**; `memory`, `--debug`, `--listing`, `--timing` y `--emit`; que `pyxpic devices` (y con él la extensión)
anuncie el chip; C y ensamblador, que siguen siendo de XC8.
