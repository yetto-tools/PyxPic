# Auditoría de objetivos (2026-12-01)

Qué se pidió, qué hay comprobado hoy y qué falta. Verificado con la CLI (`pyxpic build/asm/check`) y las pruebas de la extensión.

## 1. Leer código de MPLAB (C y ensamblador) sin instalar MPLAB/XC8

| Pedido | Estado |
|---|---|
| Ensamblador PIC-AS (`.s`) | **Cumple** para PIC16 admitidos: `pyxpic asm` verifica, ensambla y da `.hex`; `--listing`; desensamblado (`disasm`). MPASM (`.asm`) se convierte con `asm --from-mpasm`. |
| C (XC8) | **Parcial**: `pyxpic build x.c` compila un subconjunto (`docs/plan-c.md`). Ya admite `goto`, `asm("…")` y `eeprom_read/write`. Ya admite punteros a RAM, `struct`/`union`/`->`/campos de bits y varios archivos con enlazador (`docs/enlazador.md`). Faltan `float`, punteros a funciones y a punteros, y la biblioteca estándar (la IR ya tiene acceso indirecto: `AddrOf`/`Load`/`Store`). Cada construcción no admitida da un error con línea. |
| Verificar | `pyxpic check x.c`; fusibles comprobados contra el PIC (`PYC2023`, `ASM013`). |
| Depurar | `--debug` escribe `.pyxpicdbg` **y `.map`** (funciones/etiquetas en flash, variables en RAM) para Python, BASIC, C y `.s` (comprobado). |
| Código objeto y enlazador | **`pyxpic build -c x.c`** produce un objeto `.o` relocalizable (IR + símbolos) y **`pyxpic link`** los une (también `build a.c b.c`); `--emit elf` escribe además un ELF del programa enlazado (lo lee `readelf`). El `.o` es formato propio, no ELF/COFF de Microchip: no se mezcla con objetos de XC8. Solo C. |
| Código máquina / hex | **Cumple** (`.hex`, listado con palabras). |
| Sin instalar herramientas | La CLI sí. **La extensión de VS Code llamaba a XC8** para C y `.s`; ahora usa PyxPic por defecto (`pyxpic.cAsmCompiler`: `pyxpic` \| `xc8`). |

## 2. BASIC tipo PICAXE para PIC 10/12/16/18

- **PIC16**: cumple con límites (`docs/basic-picaxe.md`, `.bas`, mismas fases que Python).
- **PIC12 / PIC10 / PIC18: no existen.** Los Device Packs son solo `PIC16F887`, `PIC16F876A` y `PIC16F628A` (y estos dos últimos solo con GPIO, esperas, registros y UART). El backend es únicamente PIC14 (núcleo de 14 bits).
  - PIC12F6xx/16F: mismo núcleo de 14 bits → viable con nuevos Device Packs (el DFP `PIC10-12Fxxx` ya está en `~/.mchp_packs`).
  - PIC10F/12F5xx (12 bits, "baseline") y PIC18 (16 bits) necesitan **backends nuevos** (codificador, ensamblador, simulador, ABI). Trabajo grande, a planificar como épicas.

## 3. Pseudo-Python (solo sintaxis, sin intérprete) para 10/12/16/18

- **PIC16**: cumple (subconjunto estático compilado AOT; principio NO intérprete).
- **PIC10/12/18: mismo bloqueo que el punto 2.**

## 4. Fusibles solo del PIC elegido

- C y ensamblador: el compilador ya rechaza ajustes/valores que el PIC no tiene.
- **Nuevo en la extensión** (`vscode-pyxpic/fuses.js`): al escribir `#pragma config ` o `CONFIG `, el autocompletado ofrece **solo los fusibles y valores del PIC declarado** (`// PIC: 16F887` en C, `PROCESSOR 16F887` en `.s`), y los que no existan se subrayan en vivo, sin ejecutar el compilador.
- Python y BASIC no llevan fusibles en el fuente: van en `pyxpic.toml` (`config`), con el asistente «Configurar PIC», que ya lista solo los del Device Pack.

## Siguiente (por prioridad)

1. Device Packs de PIC12F6xx (14 bits) y completar periféricos de 16F628A/876A.
2. `.o`/`.map`/enlazador y depuración (`--debug`) para C y `.s`.
3. Ampliar C: punteros a RAM, `struct`, `asm()`, varios archivos.
4. Backends PIC10/12 baseline (12 bits) y PIC18.
