# Plan: compilar C sin XC8

**Estado: plan, sin implementar.** Hoy PyxPic no compila C: la extensión de VS Code llama a XC8.

**Objetivo** (decidido el 2026-11-29): que PyxPic haga lo que hace XC8 para los PIC16 admitidos, de modo que no haga falta instalarlo.

## Cómo encaja

Un frontend C nuevo produce la misma IR que Python y BASIC, y reutiliza el backend PIC14, el simulador y el ensamblador.
XC8 se usa **solo para desarrollar**: el mismo `.c` se compila con los dos y se compara el comportamiento en el simulador.

## Etapas

| # | Contenido | Se da por hecha cuando |
|---|---|---|
| 1 | Preprocesador de C (`#include`, macros con argumentos, `#if`) y `<xc.h>` con los registros y bits (`PORTBbits.RB0`) | los encabezados del dispositivo se procesan sin errores |
| 2 | Núcleo del lenguaje: tipos enteros y `<stdint.h>`, globales, `static`, funciones, expresiones con las conversiones de C, `if`/`for`/`while`/`switch`, arreglos globales, `const` y cadenas en flash, `#pragma config`, `__interrupt()`, `__delay_ms` | un programa completo con LCD por I2C, interrupción y EEPROM se comporta igual que compilado con XC8 |
| 3 | Reparto de RAM por grafo de llamadas (#26) | los temporales dejan de consumir RAM para siempre |
| 4 | Punteros (a RAM y a flash), arreglos locales, `struct`, `union`, `enum`, campos de bits, punteros a función | la IR admite acceso indirecto y hay pruebas diferenciales |
| 5 | `long`, `float` y la biblioteca estándar propia (`<stdio.h>`, `<string.h>`, `<stdlib.h>`, `<math.h>`) | `printf` por la UART da la misma salida |
| 6 | Ensamblador en línea (`asm()`), varios archivos, `__eeprom`, `__persistent`, `__bank()` y el resto de extensiones de XC8 | un proyecto de varios archivos enlaza |

Cada construcción no admitida debe dar un error con su línea; nunca un `.hex` distinto de lo que dice el fuente.

## Límites que conviene saber

- La biblioteca estándar de XC8 no se copia: se escribe una propia.
- La IR actual no tiene punteros: la etapa 4 la cambia, igual que el intérprete de referencia.
- XC8 optimiza más: el código de PyxPic ocupará más flash y RAM, sobre todo antes de la etapa 3.
- La recursión no se admite en estos PIC (ni en PyxPic hoy).
