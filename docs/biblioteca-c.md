# Biblioteca de C de PyxPic

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

`<string.h>`, `<stdlib.h>`, `<ctype.h>`, `<stdio.h>` y `<limits.h>` vienen con el compilador (`crates/pyxpic-c/include` y `crates/pyxpic-c/lib`). Las funciones están escritas **en C** y las compila el propio PyxPic; el enlazador (`docs/enlazador.md`) las agrega solo cuando el programa usa alguna (no hay nada que instalar ni que configurar).

| Encabezado | Qué hay |
|---|---|
| `<string.h>` | `strlen strcpy strncpy strcat strcmp strncmp strchr memcpy memmove memset memcmp` |
| `<stdlib.h>` | `abs labs atoi atol rand srand itoa utoa ltoa ultoa` (no hay `malloc`: no hay memoria dinámica) |
| `<ctype.h>` | `isdigit isxdigit isalpha isalnum isupper islower isspace ispunct isprint iscntrl toupper tolower` (ASCII) |
| `<stdio.h>` | `printf sprintf puts putchar` (con `%f`) |
| `<math.h>` | `fabs floor ceil fmod sqrt exp log log10 pow sin cos tan atan atan2`, `M_PI` (precisión ~1e-5) |
| `<limits.h>` | `CHAR_BIT INT_MAX LONG_MAX UINT_MAX ...` para char de 8 bits sin signo, int de 16 y long de 32 |

## Cadenas en RAM y en la memoria de programa

En un PIC16 una cadena puede estar en RAM (`char buf[16]`, `char *`) o en la memoria de programa (un literal `"hola"`, `const char *`). Las funciones de cadenas existen en las dos variantes y **el compilador elige la que toca según el argumento**: `strcmp(buf, "si")`, `strlen("abc")`, `strcpy(buf, "x")` funcionan sin que lo notes. `strcpy`, `strcat` y `strncpy` necesitan el destino en RAM.

## printf y sprintf

No hay `...` en estos PIC, así que `printf` y `sprintf` **se expanden al compilar**: el formato tiene que ser una cadena literal.

- Admite `%d %i %u %x %X %c %s %%`, el modificador `l` (`%ld`, `%lu`), el ancho y el relleno (`%5d`, `%02X`, `%-4d`).
- `%f` imprime un `float` (`%.2f` fija las cifras decimales; por omisión 6). `%e`/`%E` (`1.500000e+00`) y `%g`/`%G` (`1.5`, `1e+06`, sin ceros finales) con la misma precisión (`%.2e`, `%.3g`); salen las mismas cifras que con XC8 en los casos probados. Se calculan con aritmética de `float` y dan hasta 9 cifras significativas, y el ancho y las banderas (`%10e`, `%-g`) no se admiten, como en `%f`. `atof(s)` y `strtod(s, &fin)` leen signo, parte decimal y exponente (`-12.5e1`) con el mismo algoritmo que XC8 (una multiplicación o división por 10 por cada potencia, así que `"123.456"` queda un bit por debajo del valor exacto, igual que en XC8); `fin` solo vale para cadenas de RAM.
- El ancho y el relleno solo en los enteros, y la precisión solo en `%f`: `%8s`, `%-3c`, `%6.2f` o `%.3d` dan error (no se descartan en silencio).
- Como en XC8, la salida de `printf`, `puts` y `putchar` va a **`putch`, que escribe el programa** (por ejemplo, a la UART): `void putch(char c) { while (!TXIF) {} TXREG = c; }`. Si no la define, el enlace dice «símbolo sin definir 'putch'».
- `sprintf(buf, ...)` escribe en `buf` (con el 0 final) y devuelve cuántos caracteres puso.
- No es reentrante: no uses `printf` a la vez desde `main` y desde la interrupción.

## Costo

Es código C normal compilado por PyxPic: ocupa más flash que la biblioteca de XC8 (un programa con todo lo anterior usa unas 2900 palabras). El enlace solo incluye los archivos de la biblioteca que se usan (`string.c`, `stdlib.c`, `ctype.c`, `stdio.c`), no la biblioteca entera.

## `float` y `double`

`float` y `double` son lo mismo: **IEEE‑754 de 32 bits por software** (`crates/pyxpic-c/lib/float.c`, escrito en C). El compilador convierte cada `+ - * /`, comparación y conversión en una llamada a esa biblioteca, que se enlaza sola (no hace falta incluir nada para usar `float`; `<math.h>` solo para `sqrt`, `sin`...).

- Se comprobó **bit a bit contra el `f32` del anfitrión** (miles de sumas, restas, productos, divisiones y conversiones con redondeo al par más cercano) y `<math.h>` contra `f64` (error < 2e‑5).
- Límites: los subnormales se tratan como cero y un desborde da infinito; hay punteros a `float` (`float *`, `const float *`, `p++`, `p[i]`, `&x`, `p - q`) y arreglos de `float` (globales y locales, con inicializador), probados contra XC8. Falta `-mdouble=24`.
- **Costo:** es mucho código. Una suma ocupa ~1500 palabras, un producto ~1300, una división ~1000, y `printf("%f")` arrastra todo (~7300 de las 8192 palabras del PIC16F887). Úsalo con moderación; para decimales fijos hay `docs/punto-fijo.md`. El backend reordena las funciones por tamaño dentro de las páginas de 2048 palabras para perder menos flash, y reparte las variables de la RAM dando el banco 0 a las que más se usan (fuera de él cada acceso cuesta instrucciones de cambio de banco): así `__fadd` ocupa unas 1300 a 1450 palabras en vez de pasar de 2000 y un `sprintf("%f")` que antes no cabía en una página compila en ~8000 palabras.
