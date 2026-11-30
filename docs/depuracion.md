# Depuración

**Estado: etapa 1 hecha** (información de depuración). El depurador (VS Code, paso a paso, registros) son las etapas siguientes y **todavía no existe**.

## `--debug` y el archivo `.pyxpicdbg`

```
pyxpic build programa.py --debug          # también .bas y .c
pyxpic asm programa.s -mcpu=16F887 --debug
```

Además de `programa.hex` se escribe `programa.pyxpicdbg`. El `.hex` es **idéntico** con y sin `--debug`: se depura el mismo código que se graba.

Es un JSON (versión 1; agregar campos no cambia la versión):

| Campo | Contenido |
|---|---|
| `device`, `clock_hz`, `hex`, `files` | el chip, el reloj (`null` en ensamblador), el `.hex` y las rutas completas de los fuentes |
| `lines` | `[inicio, fin, archivo, línea]`: qué línea produjo cada tramo de direcciones de programa (`fin` no incluido) |
| `functions` | `name`, `start`, `end`, `interrupt`. En ensamblador, cada etiqueta de código |
| `variables` | `name`, `function` (`null` si es global), `address` (9 bits), `bytes`, `signed`, `bool`, `kind` (`global`, `array`, `parameter`, `local`) y `live` |

**`live`:** los locales y parámetros comparten RAM (`docs/backend-pic14.md`, «Solapamiento»). `live` son los tramos de programa donde su byte contiene su valor; fuera de ellos un depurador debe decir «no disponible». `null` significa siempre válido (globales, arreglos y ensamblador). Es conservador: solo cuenta como válido mientras el programa todavía va a usar el valor.

**Límites**
- Las marcas son por sentencia. Las rutinas de apoyo (`*`, `//`, `%`), las tablas y el arranque no tienen línea.
- En C, el código de funciones definidas en un encabezado `.h` se atribuye al archivo principal.
- Los temporales del compilador no aparecen.
- En BASIC las variables son globales.

Comprobado en `crates/pyxpic-cli/tests/debug.rs`: el `.hex` de todos los ejemplos no cambia, y en Python, BASIC, C y ensamblador el simulador, parado en una línea, tiene en las direcciones indicadas los valores esperados.
