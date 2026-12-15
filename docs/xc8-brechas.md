# Brechas con XC8 y PIC‑AS

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

Objetivo: que PyxPic haga lo que hace **MPLAB XC8 (C) y PIC‑AS (ensamblador)** para los PIC de 8 bits, sin instalarlos. La referencia es la documentación que trae XC8 4.00 (`MPLAB_XC8_C_Compiler_User_Guide_for_PIC` DS‑50002737L, `MPLAB_XC8_PIC_Assembler_User_Guide`, `Microchip_Unified_Standard_Library_Reference_Guide`) y el propio `xc8-cc`, con el que se comparan los programas (`PYXPIC_TEST_XC8_CC` y `PYXPIC_TEST_XC8_DFP`, ver `crates/pyxpic-c/tests/compile.rs`).

**Verificado contra XC8 4.00:** 12 programas (aritmética, 16/32 bits, control de flujo, arreglos, cadenas, punteros a RAM, `struct`/`union`/`->`/campos de bits, punteros a función, `goto`/`asm`/EEPROM, recursos del chip) dan **los mismos bytes** en el simulador compilados por los dos.

## Lenguaje C (guía §5.1, §5.3)

| Elemento | Estado |
|---|---|
| C99 (tipos, operadores, `for`/`switch`, `struct`/`union`/`enum`, `typedef`, punteros, funciones por puntero) | Sí |
| `restrict`, `inline`, `volatile` | Aceptados (XC8 ignora `restrict`) |
| `__bit` | Sí; las conversiones conservan únicamente el bit menos significativo, como XC8 (`b = 2;` da 0). Como en XC8, solo global o `static`, sin inicializador, arreglos, `sizeof`, parámetros ni miembros de `struct` (`PYC2026`). Pendiente: empaquetar 8 por byte (hoy cada uno ocupa un byte) |
| `__int24` / `__uint24` | Sí (#97): 3 bytes, aritmética, división, desplazamiento con signo, struct, `sizeof` = 3, retorno de funciones; `int24_t`/`uint24_t`, `INT24_MIN`/`INT24_MAX`/`UINT24_MAX` en `<stdint.h>`. Mismos bytes que `xc8-cc` en la batería diferencial |
| `long long` | Sí, como 32 bits (XC8 lo limita igual fuera de PIC18/gama media mejorada) |
| `float`/`double` de 32 bits | Sí (software, igual que XC8 con `-mdouble=32`); sin `long double` aparte. Punteros y arreglos de `float`, `%e`/`%g`, `atof` y `strtod` (#103), comparados con `xc8-cc`. Pendiente: `-mdouble=24` y reducir el tamaño de la biblioteca (aún ~8000 palabras con `printf("%f")`) |
| `__persistent` | Sí (el arranque no lo borra) |
| `__near`, `__far`, `__bank(n)`, `__section("x")`, `__attribute__((...))`, `__ram`, `__rom`, `__reentrant` | Aceptados **sin efecto** (como XC8 con `-maddrqual=ignore`, su valor por omisión) |
| `__at(dir)` y `@ dir` en variables propias (variables absolutas) | Sí (escalares, arreglos y structs; comprobado contra XC8) |
| `__eeprom` (escalares y arreglos) y `__EEPROM_DATA(...)` | Sí: el `.hex` sale **igual que el de XC8** (palabras desde 0x2100; las variables ordenadas por tamaño total descendente y, a igual tamaño, la declarada después primero; los bloques `__EEPROM_DATA` van antes) |
| `__IDLOC(...)`, `__CONFIG(...)` (forma antigua de configuración) | Hecho (#99): XC8 4.00 ya no los admite y da el aviso 1374 sin escribir nada; aquí se ignoran con el aviso `PYC2027` y compilan, como en XC8 (comprobado contra `xc8-cc`). Los fusibles van con `#pragma config` |
| Duplicación de funciones llamadas desde `main` y desde la interrupción | Sí (`pyxpic_ir::duplicate`): la interrupción usa su copia, como XC8 |
| Funciones con `...` (`<stdarg.h>`) | Hecho (#100): `va_list`, `va_start`, `va_arg`, `va_end`, `va_copy` con enteros y punteros a RAM (no float ni textos de la memoria de programa); la funcion variadica y quien la llama pueden estar en archivos distintos. Los argumentos de mas viajan por un area de RAM propia de cada funcion, del tamano de la llamada que mas bytes lleva |
| `#pragma` de XC8 (`intrinsic`, `warning`, `inline`, `switch`, `psect`, `printf_check`...) | Los desconocidos pasan sin efecto; falta revisarlos uno a uno |
| Macros predefinidas | Comparadas con `xc8-cc -E -dM` (4.00): `__XC8_VERSION` (40000), `_XC8_MODE_`, `_HTC_EDITION_`, `_MPC_`, `_OMNI_CODE_`, `_HAS_INT24`, además de las habituales. Faltan las que salen del Device Pack (`_BANKCOUNT_`, `_GPRCOUNT_`, `_COMMON_SIZE_`, `_FLASH_WRITE_SIZE`...) y las de `__OPTIM_*` |
| Ensamblador en línea | Hecho (#101): `asm("...")` va **en el sitio**, sin `CALL` ni `RETURN`. Nombra los globales como XC8 (`_x`, también `x`) y admite `banksel _x` / `banksel(_x)` y operandos de otro banco sin `BANKMASK` (se truncan, como en XC8). Comprobado contra `xc8-cc`. Límites: no `RETURN`/`RETLW`, no variables locales ni arreglos por nombre, el banco que un `asm()` deja seleccionado solo se conserva hasta el último `asm()` seguido (después se vuelve al banco 0) |

## Biblioteca (Microchip Unified Standard Library)

Hay `<string.h> <stdlib.h> <ctype.h> <stdio.h> <math.h> <limits.h> <stdint.h> <stdbool.h> <stddef.h> <stdarg.h> <float.h> <iso646.h> <stdnoreturn.h> <inttypes.h> <errno.h> <assert.h>` (ver `docs/biblioteca-c.md`). **Faltan** `<setjmp.h>`, `<time.h>`, `<locale.h>`, `<signal.h>`, `<complex.h>` (XC8 tampoco lo admite), y de las que existen, funciones sueltas: `sscanf`, `scanf`, `fprintf` y la familia de `FILE`. `strlcpy`, `strlcat`, `strnlen` y `stpcpy` existen aunque la biblioteca de XC8 solo las declara. En un `printf` con formato que se conoce al ejecutar (`snprintf`, `vsprintf`...) no hay `%f` ni `%s` con un literal de cadena (los argumentos variables no llevan floats ni textos de la memoria de programa); `printf` y `sprintf` con un formato literal no tienen esa limitacion. En `strspn`, `strcspn`, `strpbrk`, `strncat`, `strtok` y compañeras el primer argumento tiene que estar en RAM. `strtol` y `strtoul` (con `endptr` para cadenas de RAM; con un literal el `endptr` queda en 0), `div`, `ldiv`, `udiv` y `uldiv` ya existen (#102). `qsort` y `bsearch` funcionan con comparadores sobre tipos de mas de un byte (`const uint8_t *` apunta a la memoria de programa). `malloc`/`free` no existen (XC8 los tiene solo en gamas con pila de datos).

## Ensamblador PIC‑AS (guía del ensamblador DS50002974)

`tools/probe_as.py` ensambla un programa pequeño por directiva o instrucción con **`pic-as` real** y con `pyxpic asm` y compara el `.hex` (`PYXPIC_TEST_PIC_AS`, `PYXPIC_TEST_XC8_DFP`). Resultado: **48 de 51 casos dan el mismo `.hex`** (EQU, SET, DB/DW, ORG, IF/ELSE, REPT, IRP/IRPC, MACRO con LOCAL, BANKSEL/BANKISEL/PAGESEL, operadores, formatos de número, CONFIG, psects de datos, `#define`/`#if`, tablas con PCL, `MESSG`, `DABS` en RAM y en programa, `DDW`/`DQW`, macros `#define` con parámetros, `#` y `##`...). Los casos ALIGN, ELSIF, FNROOT e INCLUDE de la sonda dan error también en `pic-as` (defectos de la sonda; PyxPic es más permisivo ahí).

**Brechas reales que quedan:** ninguna entre los casos de la sonda (`MESSG`, `DABS`, `DDW`/`DQW` y las macros con parámetros se cerraron en #104; `DLABS` da error igual que `pic-as` en el PIC16 clásico).
- Sin auditar todavía: `EXTRN` y varios módulos, `FNCALL`/`FNSIZE`/`FNCONF`, `SIGNAT`, `EXITM`, `LIST` con opciones, todos los operadores de expresión (`float24`, `highword`, `rol`...), las opciones del enlazador (`-pNOMBRE=dirección`, clases, `delta`, `reloc`, `space`), y las instrucciones de las otras familias.

**Desbordes de operando:** `pic-as` 4.00 **trunca por omisión** (`clrf TRISD` da `0x0188`, `movlw 256` da `0x3000`) y solo da error con `-Wl,--fixupoverflow=error`; PyxPic hacía lo contrario hasta ahora y se alineó (la documentación de `pic-as` dice «error» por omisión, pero el programa real no lo hace). `bsf 3,8` sí es error en los dos (número de bit).

## Dispositivos

XC8 cubre unos 600 PIC de 8 bits (10/12/16/18, baseline, gama media, media mejorada y PIC18). PyxPic cubre **tres PIC16** de gama media clásica. Es el punto 2/3/4 de `docs/auditoria-objetivos.md`.

## Orden de trabajo

1. Dialecto de C: `__at`/`@`, `__eeprom`/`__EEPROM_DATA`, `__IDLOC`/`__CONFIG`, duplicación de funciones, `<stdarg.h>` y funciones variádicas, `asm` con variables de C.
2. Cada elemento con un programa de prueba comparado con `xc8-cc`.
3. Auditoría de PIC‑AS directiva por directiva contra su guía, con `pic-as` como referencia.
4. Más dispositivos (PIC12F6xx primero).

Pendientes y su seguimiento: los issues de GitHub con la etiqueta `xc8-compat`.
