# Plan: compilar C sin XC8

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

**Estado: etapas 1 y 3 hechas y la mayor parte de la 2: PyxPic compila un subconjunto de C** (la extensión de VS Code sigue llamando a XC8).

**Objetivo** (decidido el 2026-11-29): que PyxPic haga lo que hace XC8 para los PIC16 admitidos, de modo que no haga falta instalarlo.

## Cómo encaja

Un frontend C nuevo produce la misma IR que Python y BASIC, y reutiliza el backend PIC14, el simulador y el ensamblador.
XC8 se usa **solo para desarrollar**: el mismo `.c` se compila con los dos y se compara el comportamiento en el simulador.

## Etapas

| # | Contenido | Se da por hecha cuando |
|---|---|---|
| 1 ✅ | Preprocesador de C (`#include`, macros con argumentos, `#if`) y `<xc.h>` con los registros y bits (`PORTBbits.RB0`) | los encabezados del dispositivo se procesan sin errores |
| 2 (parcial) | Núcleo del lenguaje: tipos enteros y `<stdint.h>`, globales, `static`, funciones, expresiones con las conversiones de C, `if`/`for`/`while`/`switch`, arreglos globales, `const` y cadenas en flash, `#pragma config`, `__interrupt()`, `__delay_ms` | un programa completo con LCD por I2C, interrupción y EEPROM se comporta igual que compilado con XC8 |
| 3 ✅ | Reparto de RAM por grafo de llamadas (#26) | los temporales dejan de consumir RAM para siempre |
| 4 | Punteros (a RAM y a flash), arreglos locales, `struct`, `union`, `enum`, campos de bits, punteros a función | la IR admite acceso indirecto y hay pruebas diferenciales |
| 5 | `long`, `float` y la biblioteca estándar propia (`<stdio.h>`, `<string.h>`, `<stdlib.h>`, `<math.h>`) | `printf` por la UART da la misma salida |
| 6 | Ensamblador en línea (`asm()`), varios archivos, `__eeprom`, `__persistent`, `__bank()` y el resto de extensiones de XC8 | un proyecto de varios archivos enlaza |

Cada construcción no admitida debe dar un error con su línea; nunca un `.hex` distinto de lo que dice el fuente.

## Límites que conviene saber

- La biblioteca estándar de XC8 no se copia: se escribe una propia.
- La IR actual no tiene punteros: la etapa 4 la cambia, igual que el intérprete de referencia.
- XC8 optimiza más: el código de PyxPic ocupa más flash.
- La recursión no se admite en estos PIC (ni en PyxPic hoy).

## Etapa 1: preprocesador y `<xc.h>` (hecha)

```
pyxpic cpp programa.c -mcpu=16F887 [-I carpeta] [-D NOMBRE[=valor]] [-o salida.i]
```

- **Preprocesador** (`crates/pyxpic-c`): líneas empalmadas, comentarios, macros con y sin argumentos y variables, `#`, `##`, `__VA_ARGS__`, `#if`/`#ifdef`/`#elif` con la expresión constante completa, `#include`, `#pragma once`, `#error`, `#warning`, `__FILE__`, `__LINE__`, `__DATE__`, `__TIME__`, `__COUNTER__`. Los `#pragma` pasan a la salida. Errores `PYC10xx`.
- **Encabezados**: `<xc.h>`, `<stdint.h>`, `<stdbool.h>` y `<stddef.h>` son propios; el del dispositivo (`pic16f887.h`…) es el del DFP de Microchip sin cambios (`devices/<pic>/include`, Apache 2.0).
- **Registros y bits**: se leen las declaraciones del encabezado del dispositivo (`PORTB`, `PORTBbits.RB0`, `RB0`) y se comprueban contra el Device Pack.
- **Macros predefinidas**: las de XC8 que el código suele consultar (`__XC8`, `__PICC__`, `_16F887`, `_EEPROMSIZE`…) y `__PYXPIC__`.

**Verificado contra XC8 4.00** (`cargo test -p pyxpic-c`, con `PYXPIC_TEST_XC8_CC` y `PYXPIC_TEST_XC8_DFP`): programas de prueba de macros y condicionales, y el encabezado completo de los tres dispositivos, dan los mismos tokens.

**Falta:** `#line` se ignora con un aviso; no hay trigrafos ni `_Pragma`. `<xc.h>` aún no ofrece `eeprom_read`/`eeprom_write`, `__EEPROM_DATA` ni `_BIT_ACCESS`, y no hay biblioteca estándar. Las declaraciones se leen, pero nada comprueba todavía la sintaxis de C de tu programa.

## Etapa 2: compilar (en curso)

```
pyxpic build programa.c -mcpu=16F887        # o un comentario // PIC: 16F887 en el archivo
pyxpic check programa.c
```

**Admitido:** `char`, `short`, `int`, `long` (con y sin signo), `_Bool`, `<stdint.h>`, `enum`, `typedef`; variables globales, locales y `static`; arreglos globales y locales de enteros de 1, 2, 3 o 4 bytes por elemento (`uint16_t a[4]`, `int32_t`, `int8_t`; #112: inicializador, índice variable, `&a[i]`, `p = a`, `sizeof`; el arreglo entero cabe en 255 bytes, o sea 127 elementos de 2 bytes) y tablas y cadenas `const` en la memoria de programa; punteros `const char *` y `const uint8_t *` a esas cadenas y tablas (como parámetro o variable: `*p`, `p[i]`, `p++`, `p + n`); funciones con parámetros y retorno; todos los operadores salvo los de punteros, con las promociones y conversiones de C; `if`, `for`, `while`, `do`, `switch`, `break`, `continue`, `return`; registros y bits de `<xc.h>`; `#pragma config`, `__interrupt()`, `__delay_ms`/`__delay_us`/`_delay`, `NOP`, `CLRWDT`, `SLEEP`, `di`, `ei`.

**Verificado contra XC8 4.00** (`crates/pyxpic-c/tests/compile.rs`): siete programas dan los mismos bytes compilados por los dos y ejecutados en el simulador, y las palabras de configuración coinciden. **No probado en hardware.**

También se compararon 296 programas de expresiones aleatorias: 293 iguales. En los 3 restantes **XC8 4.00 no cumple C** (un `||` que devuelve `5` o `12` en lugar de 0 o 1, y una comparación `>=` mal evaluada); PyxPic da el resultado de C.

**Añadido después:** `goto` y etiquetas (dentro de una función), `asm("texto")` (el texto va en el sitio, sin `CALL` ni `RETURN` (#101), y nombra los globales como XC8: `_x`, `banksel _x`) y `eeprom_read(a)` / `eeprom_write(a, v)`. Probados en el simulador (`goto, asm y EEPROM` en `crates/pyxpic-c/tests/compile.rs`).

**Punteros a RAM (hecho):** `uint8_t *`, `int16_t *`, `char *`, `void *` (como bytes) y sus `const` que no son `const char`/`const uint8_t`. Admite `&x` (globales, locales, parámetros, elementos de arreglo y registros como `&PORTB`), un arreglo como puntero (`p = buf`), `*p`, `p[i]`, `p++`, `p += n`, `p + n`, `p - q`, comparaciones, `p == 0`, parámetros y variables de ese tipo. Se compila con la instrucción de IR `Load`/`Store`/`AddrOf` (`FSR`/`INDF`, con `IRP` para los bancos 2 y 3); una local cuya dirección se toma queda fuera del reparto de RAM y del optimizador. Probado en el simulador, también con arreglos en los cuatro bancos. `const char *` y `const uint8_t *` siguen apuntando a la memoria de programa. Un puntero global con `&x`, `&a[i]` o un arreglo como valor inicial (`char *p = buf;`) se inicializa antes de `main` con una funcion de arranque oculta (`__init_ptrs`). Punteros a punteros de enteros (`char **`, `int **`, hasta dos niveles; #102): `&p`, `*pp`, `pp[i]`, `(*pp)++`, parametros y variables. **No** admite: funciones que devuelvan un puntero a funcion, punteros a punteros de `const char`, de `struct` o de tres niveles.

**`struct`, `union`, campos de bits y `->` (hecho):** `struct`/`union` con etiqueta, anónimos y con `typedef`, anidados, con arreglos y punteros como miembros (incluido `struct N *next`), uniones anónimas dentro de un struct, campos de bits de hasta 8 bits (de menos a más significativo, sin cruzar bytes; sin signo), arreglos de struct, `.`/`->`, `&s`, `&s.x`, `p + 1` (escala por el tamaño), `s1 = s2` (copia byte a byte, hasta 64 bytes), `sizeof`, inicializadores `{...}` con llaves anidadas o sin ellas, y arreglos como parámetro (`char s[]`). Sin relleno: el PIC alinea a un byte, como XC8. Un struct vive en un arreglo de bytes de la IR (hasta 255 bytes) y se accede con `ArrGet`/`ArrSet` o, detrás de un puntero, con `Load`/`Store`. **Struct por valor (#102):** un parametro `struct T p` se pasa por la direccion de la variable y la funcion se copia su valor (cambiarlo no afecta a quien llama); una funcion que devuelve un struct recibe un puntero oculto al destino. Se llama con `x = f(...)`, `struct T x = f(...);`, `return f(...);` o sola (se descarta el resultado); el argumento tiene que ser una variable, y el resultado de una funcion no se usa dentro de otra expresion (`g(f())`, `f().campo`): hay que pasar por una variable. **Inicializadores designados (#102):** `{ .y = 2, .x = 1 }` y `{ [2] = 5, 8 }` en variables globales y locales; no se admiten designadores anidados (`.a.b = 1`, `[i].x = 1`). **No** admite: campos de bits de más de 8 bits (XC8 tampoco) o con signo, arreglos de struct dentro de un struct.

**Varios archivos (hecho):** `pyxpic build -c`, `pyxpic link` y `pyxpic build a.c b.c`, con `extern`, prototipos y `static` por archivo (`docs/enlazador.md`).

**Punteros a función (hecho):** `void (*fp)(void)`, `typedef uint8_t (*op_t)(uint8_t)`, arreglos (`op_t tabla[3] = {a, b, c}`), miembros de struct, parámetros, `fp = f` / `fp = &f` / `fp = 0`, `fp == f`, `if (fp)`, `fp(x)`, `(*fp)(x)`, `tabla[i](x)`, `s.cb(x)` y también entre archivos. Un puntero es un número de 8 bits (0 = ninguna) que se asigna al enlazar a las funciones cuya dirección se toma; una llamada por puntero se convierte (`pyxpic_ir::indirect`) en una cadena de comparaciones y llamadas directas a las funciones con esa firma. Así el backend no cambia, el reparto de RAM por grafo de llamadas sigue valiendo (ve todas las llamadas posibles) y la recursión por puntero se detecta. Cuesta una comparación por función candidata; hasta 255 funciones con la dirección tomada. **No** admite: tomar la dirección de la interrupción, tablas `const` de punteros a función (quita el `const`), funciones que devuelven un puntero a función, ni conversiones `(void (*)(void))x`.

**Biblioteca estándar y `float` (hechos):** `<string.h>`, `<stdlib.h>`, `<ctype.h>`, `<stdio.h>` (`printf`/`sprintf` expandidos al compilar, salida por `putch`, con `%f`), `<limits.h>`, `<math.h>` y `float`/`double` de 32 bits por software; ver `docs/biblioteca-c.md`.

**Todavía no** (error con su línea): punteros a arreglos, funciones que devuelven un puntero a función, varias dimensiones, tablas `const` de más de un byte por elemento (`const uint16_t t[]`: quita el `const`), arreglos de más de 255 bytes, y los arreglos de punteros (compilan, pero no tienen pruebas todavía). Los punteros y arreglos de `float` ya se admiten (#103). (Los enteros de 24 bits, `__int24`/`__uint24`, ya se admiten: #97; `long long` mide 32 bits, como en XC8 para estos PIC.) Tampoco `pyxpic memory` con `.c`.

**`examples/c/dino.c`** (LCD por I2C, interrupción de Timer2, botones y EEPROM) jugado 720 ticks en el simulador muestra la misma pantalla compilado por PyxPic y por XC8, y guarda el mismo récord. PyxPic ocupa 2312 palabras y 114 bytes de RAM; XC8, 1613 y 121.

**Diferencias con XC8 que conviene saber**
- Un puntero es una posición (un byte) en una sola tabla de textos de 256 bytes como mucho; las cadenas y tablas que se usan por puntero caben ahí.
- El código es más grande, sobre todo con `long`: una función no puede pasar de 2048 palabras.
- Una función no puede llamarse desde `main` y desde la interrupción (XC8 la duplica).
- `__delay_ms` y `NOP` no se admiten dentro de la interrupción.
- Una variable de 16 bits compartida con la interrupción no se lee de forma atómica (tampoco en XC8).

## Etapa 3: RAM compartida (hecha)

Los locales y temporales que no están vivos a la vez comparten bytes (`docs/backend-pic14.md`, «Solapamiento»); vale también para Python y BASIC. Se compararon 577 programas aleatorios con llamadas anidadas contra XC8 4.00: 575 iguales, y en los otros 2 el cálculo a mano según C da el resultado de PyxPic (y no el de XC8), con y sin solapamiento. **No probado en hardware.**
