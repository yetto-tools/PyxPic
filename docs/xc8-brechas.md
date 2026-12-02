# Brechas con XC8 y PIC‑AS

Objetivo: que PyxPic haga lo que hace **MPLAB XC8 (C) y PIC‑AS (ensamblador)** para los PIC de 8 bits, sin instalarlos. La referencia es la documentación que trae XC8 4.00 (`MPLAB_XC8_C_Compiler_User_Guide_for_PIC` DS‑50002737L, `MPLAB_XC8_PIC_Assembler_User_Guide`, `Microchip_Unified_Standard_Library_Reference_Guide`) y el propio `xc8-cc`, con el que se comparan los programas (`PYXPIC_TEST_XC8_CC` y `PYXPIC_TEST_XC8_DFP`, ver `crates/pyxpic-c/tests/compile.rs`).

**Verificado contra XC8 4.00:** 12 programas (aritmética, 16/32 bits, control de flujo, arreglos, cadenas, punteros a RAM, `struct`/`union`/`->`/campos de bits, punteros a función, `goto`/`asm`/EEPROM, recursos del chip) dan **los mismos bytes** en el simulador compilados por los dos.

## Lenguaje C (guía §5.1, §5.3)

| Elemento | Estado |
|---|---|
| C99 (tipos, operadores, `for`/`switch`, `struct`/`union`/`enum`, `typedef`, punteros, funciones por puntero) | Sí |
| `restrict`, `inline`, `volatile` | Aceptados (XC8 ignora `restrict`) |
| `__bit` | Sí; **diferencia:** XC8 trunca al bit menos significativo (`__bit b = 2;` da 0), PyxPic lo trata como `_Bool` (da 1) |
| `__int24` / `__uint24` | **Falta** (error con su línea) |
| `long long` | Sí, como 32 bits (XC8 lo limita igual fuera de PIC18/gama media mejorada) |
| `float`/`double` de 32 bits | Sí (software, igual que XC8 con `-mdouble=32`); sin `long double` aparte |
| `__persistent` | Sí (el arranque no lo borra) |
| `__near`, `__far`, `__bank(n)`, `__section("x")`, `__attribute__((...))`, `__ram`, `__rom`, `__reentrant` | Aceptados **sin efecto** (como XC8 con `-maddrqual=ignore`, su valor por omisión) |
| `__at(dir)` y `@ dir` en variables propias (variables absolutas) | Sí (escalares, arreglos y structs; comprobado contra XC8) |
| `__eeprom` (escalares y arreglos) y `__EEPROM_DATA(...)` | Sí: el `.hex` sale **igual que el de XC8** (palabras desde 0x2100; las variables ordenadas por tamaño total descendente y, a igual tamaño, la declarada después primero; los bloques `__EEPROM_DATA` van antes) |
| `__IDLOC(...)`, `__CONFIG(...)` (forma antigua de configuración) | **Falta** (`#pragma config` sí) |
| Duplicación de funciones llamadas desde `main` y desde la interrupción | Sí (`pyxpic_ir::duplicate`): la interrupción usa su copia, como XC8 |
| Funciones con `...` (`<stdarg.h>`) | **Falta** (`printf`/`sprintf` sí, expandidos al compilar) |
| `#pragma` de XC8 (`intrinsic`, `warning`, `inline`, `switch`, `psect`, `printf_check`...) | Los desconocidos pasan sin efecto; falta revisarlos uno a uno |
| Macros predefinidas | Las habituales; falta compararlas con la lista de §5.14.2 |
| Ensamblador en línea | `asm("...")` por una rutina auxiliar (cuesta `CALL`+`RETURN`); **falta** nombrar variables de C desde el ensamblador (`_x`) |

## Biblioteca (Microchip Unified Standard Library)

Hay `<string.h> <stdlib.h> <ctype.h> <stdio.h> <math.h> <limits.h> <stdint.h> <stdbool.h> <stddef.h>` (ver `docs/biblioteca-c.md`). **Faltan** `<stdarg.h>`, `<float.h>`, `<inttypes.h>`, `<errno.h>`, `<assert.h>`, `<setjmp.h>`, `<time.h>`, `<locale.h>`, `<signal.h>`, `<stdnoreturn.h>`, `<iso646.h>`, `<complex.h>` (XC8 tampoco lo admite), y de las que existen, funciones sueltas (`strtol`, `strstr`, `strtok`, `atof`, `qsort`, `bsearch`, `snprintf`...). `malloc`/`free` no existen (XC8 los tiene solo en gamas con pila de datos).

## Ensamblador PIC‑AS (guía del ensamblador)

El ensamblador de PyxPic acepta un subconjunto de PIC‑AS (`PSECT`, `CONFIG`, macros, `GLOBAL`/`EXTRN` básicos, ver `docs/asm-pic14.md`). **Está por auditar contra la guía**: directivas (`ALIGN`, `ORG`, `DB`/`DW`/`DS`, `IF`/`ELSE`/`ENDIF`, `REPT`, `IRP`, `FNCALL`/`FNROOT`, `BANKISEL`...), operadores de expresión, opciones del enlazador (`-pNOMBRE=dirección`, clases, `delta`, `reloc`, `space`), el conjunto completo de instrucciones y de dispositivos (hoy solo PIC16F887, PIC16F876A, PIC16F628A).

## Dispositivos

XC8 cubre unos 600 PIC de 8 bits (10/12/16/18, baseline, gama media, media mejorada y PIC18). PyxPic cubre **tres PIC16** de gama media clásica. Es el punto 2/3/4 de `docs/auditoria-objetivos.md`.

## Orden de trabajo

1. Dialecto de C: `__at`/`@`, `__eeprom`/`__EEPROM_DATA`, `__IDLOC`/`__CONFIG`, `__int24`, `__bit` exacto, duplicación de funciones, `<stdarg.h>` y funciones variádicas, `asm` con variables de C.
2. Cada elemento con un programa de prueba comparado con `xc8-cc`.
3. Auditoría de PIC‑AS directiva por directiva contra su guía, con `pic-as` como referencia.
4. Más dispositivos (PIC12F6xx primero).
