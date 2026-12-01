# Biblioteca de C de PyxPic

`<string.h>`, `<stdlib.h>`, `<ctype.h>`, `<stdio.h>` y `<limits.h>` vienen con el compilador (`crates/pyxpic-c/include` y `crates/pyxpic-c/lib`). Las funciones están escritas **en C** y las compila el propio PyxPic; el enlazador (`docs/enlazador.md`) las agrega solo cuando el programa usa alguna (no hay nada que instalar ni que configurar).

| Encabezado | Qué hay |
|---|---|
| `<string.h>` | `strlen strcpy strncpy strcat strcmp strncmp strchr memcpy memmove memset memcmp` |
| `<stdlib.h>` | `abs labs atoi atol rand srand itoa utoa ltoa ultoa` (no hay `malloc`: no hay memoria dinámica) |
| `<ctype.h>` | `isdigit isxdigit isalpha isalnum isupper islower isspace ispunct isprint iscntrl toupper tolower` (ASCII) |
| `<stdio.h>` | `printf sprintf puts putchar` |
| `<limits.h>` | `CHAR_BIT INT_MAX LONG_MAX UINT_MAX ...` para char de 8 bits sin signo, int de 16 y long de 32 |

## Cadenas en RAM y en la memoria de programa

En un PIC16 una cadena puede estar en RAM (`char buf[16]`, `char *`) o en la memoria de programa (un literal `"hola"`, `const char *`). Las funciones de cadenas existen en las dos variantes y **el compilador elige la que toca según el argumento**: `strcmp(buf, "si")`, `strlen("abc")`, `strcpy(buf, "x")` funcionan sin que lo notes. `strcpy`, `strcat` y `strncpy` necesitan el destino en RAM.

## printf y sprintf

No hay `...` en estos PIC, así que `printf` y `sprintf` **se expanden al compilar**: el formato tiene que ser una cadena literal.

- Admite `%d %i %u %x %X %c %s %%`, el modificador `l` (`%ld`, `%lu`), el ancho y el relleno (`%5d`, `%02X`, `%-4d`).
- `%f` (decimales) todavía no.
- Como en XC8, la salida de `printf`, `puts` y `putchar` va a **`putch`, que escribe el programa** (por ejemplo, a la UART): `void putch(char c) { while (!TXIF) {} TXREG = c; }`. Si no la define, el enlace dice «símbolo sin definir 'putch'».
- `sprintf(buf, ...)` escribe en `buf` (con el 0 final) y devuelve cuántos caracteres puso.
- No es reentrante: no uses `printf` a la vez desde `main` y desde la interrupción.

## Costo

Es código C normal compilado por PyxPic: ocupa más flash que la biblioteca de XC8 (un programa con todo lo anterior usa unas 2900 palabras). El enlace solo incluye los archivos de la biblioteca que se usan (`string.c`, `stdlib.c`, `ctype.c`, `stdio.c`), no la biblioteca entera.
