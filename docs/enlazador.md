# Enlazador y objetos (`.o`)

> **Cambio de rumbo (2026-12-14): el C y el ensamblador PIC-AS se compilan siempre con `xc8-cc` y `pic-as` de Microchip, instalados en el equipo.**
> `pyxpic` los ejecuta (`build`, `check`, `cpp`, `asm`, `link`, `objdump`) y muestra sus mensajes; ya no compila C ni ensamblador por su cuenta. Solo Python y BASIC se compilan con PyxPic.
> Este documento describe el compilador propio que se hizo antes: se conserva como referencia de cómo funciona XC8 y de lo que se probó, pero `pyxpic` ya no lo usa para C/ASM.

**Estado: primera entrega, solo para C.** PyxPic compila cada `.c` a un **objeto relocalizable** y un enlazador los une en un solo programa.

```
pyxpic build -c lib.c  -o lib.o           # un objeto por archivo (-mcpu, -I, -D, --debug como en build)
pyxpic build -c main.c -o main.o
pyxpic link main.o lib.o -o programa.hex  # [--listing] [--timing] [--debug] [--emit elf] [--no-opt] [--config AJUSTE=VALOR] [-mcpu=...]
pyxpic build main.c lib.c -o programa.hex # lo mismo en un paso
```

## Qué es un objeto

Un `.o` es JSON compacto (formato `pyxpic-object`, versión 1; `--pretty` lo escribe con sangría) con:

- la **IR** del archivo (sin optimizar: el enlace optimiza el programa completo),
- los símbolos que **exporta** (funciones, variables, arreglos y structs que no son `static`) y los que **importa** (lo que declaró con `extern` o con un prototipo y define otro archivo; en la IR son marcadores sin cuerpo),
- los `#pragma config` y el PIC.

Como el reparto de RAM (#26) y las optimizaciones necesitan ver todo el programa, el enlazador trabaja **sobre la IR**: renumera funciones, variables, arreglos y tablas, resuelve cada importación con la exportación del mismo nombre y deja un único módulo para el backend (que sigue siendo el mismo para un archivo y para varios). No es un enlazador de código máquina con reubicaciones; el `.hex` sale igual que si se hubiera compilado todo junto (la prueba compara byte a byte).

## Qué comprueba el enlace

- símbolo sin definir, o definido dos veces (con los archivos que lo definen),
- que una declaración `extern` / prototipo coincida con la definición (tipo de variable; parámetros y retorno de la función),
- que todos sean del mismo PIC, que `#pragma config` no se contradiga, que haya `main` y una sola `__interrupt()`,
- recursión, llamadas compartidas entre `main` y la interrupción y profundidad de la pila, sobre el programa completo.

Dos `static` con el mismo nombre en archivos distintos no chocan.

## Límites

- **Solo C.** Python, BASIC y ensamblador siguen compilándose como programa completo (el ensamblador ya reparte código con `PSECT`).
- **Cadenas y tablas por puntero (`const char *`) en un solo archivo.** Esos punteros son posiciones en una única tabla de textos de la memoria de programa; si dos archivos la usan, el enlace lo dice. Las tablas `const` de un archivo no se comparten por `extern` con otro.
- Un `extern` de un arreglo sin tamaño (`extern uint8_t b[];`) toma el tamaño de su definición.
- El objeto no es ELF ni MPLAB: `pyxpic build --emit elf` sigue produciendo el ELF del programa ya enlazado (`docs/auditoria-objetivos.md`).

## Ver un objeto

`pyxpic objdump lib.o` imprime la cabecera, los `#pragma config`, los símbolos que exporta e importa y la IR, sin abrir el JSON. Se eligió JSON y no YAML porque el objeto lo escribe y lo lee la herramienta, no una persona; si el tamaño llegara a importar, el cambio sería un formato binario (con `objdump` para verlo), no YAML.
